use tree_sitter::{Node, Parser};

use crate::model::{LineRange, MethodId};

#[derive(Debug, Clone, PartialEq)]
pub struct JavaFile {
    pub path: String,
    pub package: String,
    pub imports: Vec<Import>,
    pub types: Vec<TypeDecl>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub path: String,
    pub wildcard: bool,
    pub is_static: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TypeKind {
    Class,
    Interface,
    Enum,
    Record,
    Annotation,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeDecl {
    pub fqcn: String,
    pub simple: String,
    pub kind: TypeKind,
    pub is_abstract: bool,
    pub annotations: Vec<Annotation>,
    pub extends: Vec<String>,
    pub implements: Vec<String>,
    pub fields: Vec<Field>,
    pub methods: Vec<JavaMethod>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub type_name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub name: String,
    pub args: Vec<(String, Vec<String>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JavaMethod {
    pub name: String,
    pub params: Vec<Field>,
    pub return_type: Option<String>,
    pub annotations: Vec<Annotation>,
    pub range: LineRange,
    pub locals: Vec<Local>,
    pub calls: Vec<CallSite>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Local {
    pub name: String,
    pub type_name: Option<String>,
    pub inferred: bool,
    pub byte: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Receiver {
    None,
    This,
    Super,
    Name(String),
    ThisField(String),
    Call(Box<CallSite>),
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CallKind {
    Method,
    Constructor,
    MethodRef,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CallSite {
    pub kind: CallKind,
    pub receiver: Receiver,
    pub name: String,
    pub arg_count: usize,
    pub line: u32,
    pub byte: usize,
    pub in_lambda: bool,
}

pub fn method_id(fqcn: &str, m: &JavaMethod) -> MethodId {
    let params: Vec<&str> = m.params.iter().map(|p| p.type_name.as_str()).collect();
    format!("{fqcn}#{}({})", m.name, params.join(","))
}

pub fn parse_java(path: &str, text: &str) -> JavaFile {
    let mut file = JavaFile {
        path: path.to_string(),
        package: String::new(),
        imports: Vec::new(),
        types: Vec::new(),
    };
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_java::LANGUAGE.into())
        .is_err()
    {
        return file;
    }
    let Some(tree) = parser.parse(text, None) else {
        return file;
    };
    let cx = Cx { src: text };
    cx.top_level(tree.root_node(), &mut file);
    file
}

struct Cx<'a> {
    src: &'a str,
}

fn kids(n: Node<'_>) -> Vec<Node<'_>> {
    let mut c = n.walk();
    n.children(&mut c).collect()
}

fn is_comment(n: Node<'_>) -> bool {
    matches!(n.kind(), "line_comment" | "block_comment")
}

fn line_of(n: Node<'_>) -> u32 {
    n.start_position().row as u32 + 1
}

impl<'a> Cx<'a> {
    fn text(&self, n: Node<'_>) -> &'a str {
        self.src.get(n.byte_range()).unwrap_or("")
    }

    fn top_level(&self, root: Node<'_>, file: &mut JavaFile) {
        for n in kids(root) {
            match n.kind() {
                "package_declaration" => {
                    if let Some(name) = kids(n)
                        .into_iter()
                        .find(|k| matches!(k.kind(), "scoped_identifier" | "identifier"))
                    {
                        file.package = self.text(name).to_string();
                    }
                }
                "import_declaration" => {
                    let parts = kids(n);
                    if let Some(name) = parts
                        .iter()
                        .find(|k| matches!(k.kind(), "scoped_identifier" | "identifier"))
                    {
                        file.imports.push(Import {
                            path: self.text(*name).to_string(),
                            wildcard: parts.iter().any(|k| k.kind() == "asterisk"),
                            is_static: parts.iter().any(|k| k.kind() == "static"),
                        });
                    }
                }
                "ERROR" => self.top_level(n, file),
                _ => {
                    if let Some(kind) = type_kind(n.kind()) {
                        let prefix = file.package.clone();
                        self.type_decl(n, kind, &prefix, &mut file.types);
                    }
                }
            }
        }
    }

    fn type_decl(&self, n: Node<'_>, kind: TypeKind, prefix: &str, out: &mut Vec<TypeDecl>) {
        let Some(name) = n.child_by_field_name("name") else {
            return;
        };
        let simple = self.text(name).to_string();
        let fqcn = if prefix.is_empty() {
            simple.clone()
        } else {
            format!("{prefix}.{simple}")
        };
        let mut decl = TypeDecl {
            fqcn: fqcn.clone(),
            simple,
            kind,
            is_abstract: self.modifier_tokens(n).iter().any(|m| m == "abstract"),
            annotations: self.annotations(n),
            extends: Vec::new(),
            implements: Vec::new(),
            fields: Vec::new(),
            methods: Vec::new(),
        };
        for k in kids(n) {
            match k.kind() {
                "superclass" => decl.extends.extend(self.type_list(k)),
                "super_interfaces" => decl.implements.extend(self.type_list(k)),
                "extends_interfaces" => decl.extends.extend(self.type_list(k)),
                _ => {}
            }
        }
        if kind == TypeKind::Record
            && let Some(params) = n.child_by_field_name("parameters")
        {
            decl.fields.extend(self.params(params));
        }
        let idx = out.len();
        out.push(decl);
        if let Some(body) = n.child_by_field_name("body") {
            let mut nested = Vec::new();
            let mut fields = Vec::new();
            let mut methods = Vec::new();
            self.members(body, &fqcn, &mut fields, &mut methods, &mut nested);
            out[idx].fields.extend(fields);
            out[idx].methods = methods;
            out.extend(nested);
        }
    }

    fn members(
        &self,
        body: Node<'_>,
        fqcn: &str,
        fields: &mut Vec<Field>,
        methods: &mut Vec<JavaMethod>,
        nested: &mut Vec<TypeDecl>,
    ) {
        for n in kids(body) {
            match n.kind() {
                "field_declaration" => fields.extend(self.field_decl(n)),
                "method_declaration"
                | "constructor_declaration"
                | "compact_constructor_declaration" => {
                    if let Some(m) = self.method(n) {
                        methods.push(m);
                    }
                }
                "enum_body_declarations" | "ERROR" => {
                    self.members(n, fqcn, fields, methods, nested)
                }
                k => {
                    if let Some(kind) = type_kind(k) {
                        self.type_decl(n, kind, fqcn, nested);
                    }
                }
            }
        }
    }

    fn type_list(&self, n: Node<'_>) -> Vec<String> {
        let mut out = Vec::new();
        for k in kids(n) {
            match k.kind() {
                "type_list" => out.extend(self.type_list(k)),
                _ if k.is_named() && !is_comment(k) => out.push(self.type_name(k)),
                _ => {}
            }
        }
        out
    }

    fn type_name(&self, n: Node<'_>) -> String {
        match n.kind() {
            "generic_type" => n
                .named_child(0)
                .map(|c| self.type_name(c))
                .unwrap_or_default(),
            "array_type" => {
                let elem = n
                    .child_by_field_name("element")
                    .map(|c| self.type_name(c))
                    .unwrap_or_default();
                format!("{elem}[]")
            }
            "annotated_type" => {
                let mut c = n.walk();
                let last = n.named_children(&mut c).last();
                last.map(|t| self.type_name(t)).unwrap_or_default()
            }
            "scoped_type_identifier" => {
                // `Outer<A>.Inner` keeps only the names
                let names: Vec<String> = kids(n)
                    .into_iter()
                    .filter(|k| {
                        k.is_named() && !matches!(k.kind(), "marker_annotation" | "annotation")
                    })
                    .map(|k| self.type_name(k))
                    .collect();
                names.join(".")
            }
            _ => self.text(n).to_string(),
        }
    }

    fn modifier_tokens(&self, n: Node<'_>) -> Vec<String> {
        kids(n)
            .into_iter()
            .find(|k| k.kind() == "modifiers")
            .map(|m| {
                kids(m)
                    .into_iter()
                    .filter(|k| !k.is_named())
                    .map(|k| k.kind().to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn annotations(&self, n: Node<'_>) -> Vec<Annotation> {
        let Some(mods) = kids(n).into_iter().find(|k| k.kind() == "modifiers") else {
            return Vec::new();
        };
        kids(mods)
            .into_iter()
            .filter(|k| matches!(k.kind(), "marker_annotation" | "annotation"))
            .map(|a| self.annotation(a))
            .collect()
    }

    fn annotation(&self, a: Node<'_>) -> Annotation {
        let name = a
            .child_by_field_name("name")
            .map(|n| self.text(n))
            .unwrap_or("");
        let name = name.rsplit('.').next().unwrap_or(name).to_string();
        let mut args = Vec::new();
        if let Some(list) = a.child_by_field_name("arguments") {
            for k in kids(list) {
                if !k.is_named() || is_comment(k) {
                    continue;
                }
                if k.kind() == "element_value_pair" {
                    let key = k
                        .child_by_field_name("key")
                        .map(|n| self.text(n))
                        .unwrap_or("value");
                    let vals = k
                        .child_by_field_name("value")
                        .map(|v| self.values(v))
                        .unwrap_or_default();
                    args.push((key.to_string(), vals));
                } else {
                    args.push(("value".to_string(), self.values(k)));
                }
            }
        }
        Annotation { name, args }
    }

    fn values(&self, n: Node<'_>) -> Vec<String> {
        match n.kind() {
            "element_value_array_initializer" => kids(n)
                .into_iter()
                .filter(|k| k.is_named() && !is_comment(*k))
                .flat_map(|k| self.values(k))
                .collect(),
            "string_literal" => vec![self.text(n).trim_matches('"').to_string()],
            _ => vec![self.text(n).to_string()],
        }
    }

    fn field_decl(&self, n: Node<'_>) -> Vec<Field> {
        let Some(ty) = n.child_by_field_name("type") else {
            return Vec::new();
        };
        let type_name = self.type_name(ty);
        kids(n)
            .into_iter()
            .filter(|k| k.kind() == "variable_declarator")
            .filter_map(|d| d.child_by_field_name("name"))
            .map(|name| Field {
                name: self.text(name).to_string(),
                type_name: type_name.clone(),
            })
            .collect()
    }

    fn params(&self, list: Node<'_>) -> Vec<Field> {
        let mut out = Vec::new();
        for p in kids(list) {
            match p.kind() {
                "formal_parameter" => {
                    if let (Some(ty), Some(name)) =
                        (p.child_by_field_name("type"), p.child_by_field_name("name"))
                    {
                        out.push(Field {
                            name: self.text(name).to_string(),
                            type_name: self.type_name(ty),
                        });
                    }
                }
                "spread_parameter" => {
                    let parts = kids(p);
                    let ty = parts.iter().find(|k| {
                        k.is_named()
                            && !is_comment(**k)
                            && !matches!(k.kind(), "modifiers" | "variable_declarator")
                    });
                    let name = parts
                        .iter()
                        .find(|k| k.kind() == "variable_declarator")
                        .and_then(|d| d.child_by_field_name("name"));
                    if let (Some(ty), Some(name)) = (ty, name) {
                        out.push(Field {
                            name: self.text(name).to_string(),
                            type_name: format!("{}[]", self.type_name(*ty)),
                        });
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn method(&self, n: Node<'_>) -> Option<JavaMethod> {
        let is_ctor = n.kind() != "method_declaration";
        let name = if is_ctor {
            "<init>".to_string()
        } else {
            self.text(n.child_by_field_name("name")?).to_string()
        };
        let params = n
            .child_by_field_name("parameters")
            .map(|p| self.params(p))
            .unwrap_or_default();
        let return_type = if is_ctor {
            None
        } else {
            n.child_by_field_name("type").map(|t| self.type_name(t))
        };
        let mut locals = Vec::new();
        let mut calls = Vec::new();
        if let Some(body) = n.child_by_field_name("body") {
            self.walk_body(body, false, &mut locals, &mut calls);
        }
        Some(JavaMethod {
            name,
            params,
            return_type,
            annotations: self.annotations(n),
            range: LineRange {
                start: self.range_start(n),
                end: n.end_position().row as u32 + 1,
            },
            locals,
            calls,
        })
    }

    /// First line of the comment block directly above the node, else the node's own first line.
    /// Annotations are part of the node already.
    fn range_start(&self, n: Node<'_>) -> u32 {
        let mut start = n;
        while let Some(prev) = start.prev_sibling() {
            if !is_comment(prev) || prev.end_position().row + 1 < start.start_position().row {
                break;
            }
            let line_start = self.src[..prev.start_byte()]
                .rfind('\n')
                .map_or(0, |i| i + 1);
            if !self.src[line_start..prev.start_byte()].trim().is_empty() {
                break;
            }
            start = prev;
        }
        line_of(start)
    }

    fn walk_body(
        &self,
        n: Node<'_>,
        in_lambda: bool,
        locals: &mut Vec<Local>,
        calls: &mut Vec<CallSite>,
    ) {
        match n.kind() {
            "local_variable_declaration" => self.local(n, locals),
            "enhanced_for_statement" => self.for_local(n, locals),
            "lambda_expression" => self.lambda_params(n, locals),
            "method_invocation" => calls.push(self.method_call(n, in_lambda)),
            "object_creation_expression" => calls.push(self.ctor_call(n, in_lambda)),
            "method_reference" => calls.push(self.method_ref(n, in_lambda)),
            _ => {}
        }
        let inner = in_lambda || n.kind() == "lambda_expression";
        for k in kids(n) {
            self.walk_body(k, inner, locals, calls);
        }
    }

    fn local(&self, n: Node<'_>, out: &mut Vec<Local>) {
        let Some(ty) = n.child_by_field_name("type") else {
            return;
        };
        let inferred = self.text(ty) == "var";
        for d in kids(n)
            .into_iter()
            .filter(|k| k.kind() == "variable_declarator")
        {
            let Some(name) = d.child_by_field_name("name") else {
                continue;
            };
            let type_name = if inferred {
                d.child_by_field_name("value")
                    .filter(|v| v.kind() == "object_creation_expression")
                    .and_then(|v| v.child_by_field_name("type"))
                    .map(|t| self.type_name(t))
            } else {
                Some(self.type_name(ty))
            };
            out.push(Local {
                name: self.text(name).to_string(),
                type_name,
                inferred,
                byte: n.start_byte(),
            });
        }
    }

    fn for_local(&self, n: Node<'_>, out: &mut Vec<Local>) {
        let (Some(ty), Some(name)) = (n.child_by_field_name("type"), n.child_by_field_name("name"))
        else {
            return;
        };
        let inferred = self.text(ty) == "var";
        out.push(Local {
            name: self.text(name).to_string(),
            type_name: if inferred {
                None
            } else {
                Some(self.type_name(ty))
            },
            inferred,
            byte: n.start_byte(),
        });
    }

    /// Lambda parameters shadow fields of the same name, so they are recorded as locals.
    fn lambda_params(&self, n: Node<'_>, out: &mut Vec<Local>) {
        let Some(p) = n.child_by_field_name("parameters") else {
            return;
        };
        let untyped = |name: &str| Local {
            name: name.to_string(),
            type_name: None,
            inferred: true,
            byte: n.start_byte(),
        };
        match p.kind() {
            "identifier" => out.push(untyped(self.text(p))),
            "inferred_parameters" => {
                for k in kids(p).into_iter().filter(|k| k.kind() == "identifier") {
                    out.push(untyped(self.text(k)));
                }
            }
            "formal_parameters" => {
                for f in self.params(p) {
                    out.push(Local {
                        name: f.name,
                        type_name: Some(f.type_name),
                        inferred: false,
                        byte: n.start_byte(),
                    });
                }
            }
            _ => {}
        }
    }

    fn arg_count(&self, n: Node<'_>) -> usize {
        n.child_by_field_name("arguments")
            .map(|a| {
                kids(a)
                    .into_iter()
                    .filter(|k| k.is_named() && !is_comment(*k))
                    .count()
            })
            .unwrap_or(0)
    }

    fn method_call(&self, n: Node<'_>, in_lambda: bool) -> CallSite {
        let name_node = n.child_by_field_name("name");
        let receiver = match n.child_by_field_name("object") {
            None => Receiver::None,
            Some(o) => self.receiver(o, in_lambda),
        };
        CallSite {
            kind: CallKind::Method,
            receiver,
            name: name_node
                .map(|x| self.text(x).to_string())
                .unwrap_or_default(),
            arg_count: self.arg_count(n),
            line: line_of(name_node.unwrap_or(n)),
            byte: name_node.unwrap_or(n).start_byte(),
            in_lambda,
        }
    }

    fn receiver(&self, o: Node<'_>, in_lambda: bool) -> Receiver {
        match o.kind() {
            "this" => Receiver::This,
            "super" => Receiver::Super,
            "identifier" | "type_identifier" => Receiver::Name(self.text(o).to_string()),
            "field_access" => {
                let obj = o.child_by_field_name("object");
                let field = o.child_by_field_name("field");
                match (obj, field) {
                    (Some(obj), Some(field)) if obj.kind() == "this" => {
                        Receiver::ThisField(self.text(field).to_string())
                    }
                    _ => Receiver::Unknown,
                }
            }
            "method_invocation" => Receiver::Call(Box::new(self.method_call(o, in_lambda))),
            "object_creation_expression" => Receiver::Call(Box::new(self.ctor_call(o, in_lambda))),
            _ => Receiver::Unknown,
        }
    }

    fn ctor_call(&self, n: Node<'_>, in_lambda: bool) -> CallSite {
        let ty = n.child_by_field_name("type");
        CallSite {
            kind: CallKind::Constructor,
            receiver: ty
                .map(|t| Receiver::Name(self.type_name(t)))
                .unwrap_or(Receiver::Unknown),
            name: "<init>".to_string(),
            arg_count: self.arg_count(n),
            line: line_of(ty.unwrap_or(n)),
            byte: ty.unwrap_or(n).start_byte(),
            in_lambda,
        }
    }

    fn method_ref(&self, n: Node<'_>, in_lambda: bool) -> CallSite {
        let text = self.text(n);
        let (left, right) = text.split_once("::").unwrap_or((text, ""));
        let left = left.trim();
        let right = right.trim();
        let receiver = match left {
            "this" => Receiver::This,
            "super" => Receiver::Super,
            l if !l.is_empty()
                && l.chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '$') =>
            {
                Receiver::Name(l.to_string())
            }
            _ => Receiver::Unknown,
        };
        CallSite {
            kind: CallKind::MethodRef,
            receiver,
            name: if right == "new" {
                "<init>".to_string()
            } else {
                right.to_string()
            },
            arg_count: 0,
            line: line_of(n),
            byte: n.start_byte(),
            in_lambda,
        }
    }
}

fn type_kind(kind: &str) -> Option<TypeKind> {
    match kind {
        "class_declaration" => Some(TypeKind::Class),
        "interface_declaration" => Some(TypeKind::Interface),
        "enum_declaration" => Some(TypeKind::Enum),
        "record_declaration" => Some(TypeKind::Record),
        "annotation_type_declaration" => Some(TypeKind::Annotation),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_type(src: &str) -> TypeDecl {
        parse_java("A.java", src).types.remove(0)
    }

    fn method(src: &str) -> JavaMethod {
        first_type(src).methods.remove(0)
    }

    fn call<'a>(m: &'a JavaMethod, name: &str, f: impl Fn(&CallSite) -> bool) -> &'a CallSite {
        m.calls
            .iter()
            .find(|c| c.name == name && f(c))
            .unwrap_or_else(|| panic!("no call {name}"))
    }

    #[test]
    fn package_and_imports() {
        let f = parse_java(
            "A.java",
            "package com.acme;\nimport com.x.Foo;\nimport com.y.*;\nimport static com.z.U.f;\nclass A {}",
        );
        assert_eq!(f.package, "com.acme");
        let got: Vec<(&str, bool, bool)> = f
            .imports
            .iter()
            .map(|i| (i.path.as_str(), i.wildcard, i.is_static))
            .collect();
        assert_eq!(
            got,
            vec![
                ("com.x.Foo", false, false),
                ("com.y", true, false),
                ("com.z.U.f", false, true)
            ]
        );
    }

    #[test]
    fn extends_implements_strip_generics() {
        let t = first_type("class A extends Base<String> implements Foo<Bar>, Baz {}");
        assert_eq!(t.extends, vec!["Base"]);
        assert_eq!(t.implements, vec!["Foo", "Baz"]);
    }

    #[test]
    fn interface_extends() {
        let t = first_type("interface I extends J, K {}");
        assert_eq!(t.kind, TypeKind::Interface);
        assert_eq!(t.extends, vec!["J", "K"]);
    }

    #[test]
    fn nested_type_fqcn() {
        let f = parse_java(
            "A.java",
            "package com.acme;\nclass Outer { static class Inner {} }",
        );
        let names: Vec<&str> = f.types.iter().map(|t| t.fqcn.as_str()).collect();
        assert_eq!(names, vec!["com.acme.Outer", "com.acme.Outer.Inner"]);
    }

    #[test]
    fn fields_with_multiple_declarators() {
        let t = first_type("class A { private int a, b; List<Order> orders; }");
        let got: Vec<(&str, &str)> = t
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.type_name.as_str()))
            .collect();
        assert_eq!(got, vec![("a", "int"), ("b", "int"), ("orders", "List")]);
    }

    #[test]
    fn annotation_arguments() {
        let src = r#"class A {
  @GetMapping("/{id}") void a() {}
  @RequestMapping(value = "/x", method = RequestMethod.POST) void b() {}
  @KafkaListener(topics = {"a", "b"}) void c() {}
  @org.springframework.web.bind.annotation.PostMapping void d() {}
}"#;
        let t = first_type(src);
        let ann = |i: usize| t.methods[i].annotations[0].clone();
        assert_eq!(ann(0).name, "GetMapping");
        assert_eq!(
            ann(0).args,
            vec![("value".to_string(), vec!["/{id}".to_string()])]
        );
        assert_eq!(
            ann(1).args,
            vec![
                ("value".to_string(), vec!["/x".to_string()]),
                ("method".to_string(), vec!["RequestMethod.POST".to_string()]),
            ]
        );
        assert_eq!(
            ann(2).args,
            vec![("topics".to_string(), vec!["a".to_string(), "b".to_string()])]
        );
        assert_eq!(ann(3).name, "PostMapping");
        assert!(ann(3).args.is_empty());
    }

    #[test]
    fn range_includes_javadoc_and_annotations() {
        let src = "package com.acme;\nclass A {\n/**\n * doc\n */\n@Override\npublic String toString() {\nreturn \"\";\n}\n}\n";
        let m = method(src);
        assert_eq!((m.range.start, m.range.end), (3, 9));
    }

    #[test]
    fn range_ignores_trailing_comment_of_previous_line() {
        let src = "class A {\nint x; // note\nvoid m() {}\n}\n";
        let m = method(src);
        assert_eq!(m.range.start, 3);
    }

    #[test]
    fn constructor_name() {
        let f = parse_java("A.java", "package com.acme;\nclass A { A(String s) {} }");
        let t = &f.types[0];
        assert_eq!(t.methods[0].name, "<init>");
        assert_eq!(
            method_id(&t.fqcn, &t.methods[0]),
            "com.acme.A#<init>(String)"
        );
    }

    #[test]
    fn locals() {
        let m = method(
            "class A { void m() { Foo f = make(); var x = new Bar(); var y = compute(); } }",
        );
        let got: Vec<(&str, Option<&str>, bool)> = m
            .locals
            .iter()
            .map(|l| (l.name.as_str(), l.type_name.as_deref(), l.inferred))
            .collect();
        assert_eq!(
            got,
            vec![
                ("f", Some("Foo"), false),
                ("x", Some("Bar"), true),
                ("y", None, true)
            ]
        );
    }

    #[test]
    fn for_each_and_lambda_params_are_locals() {
        let m = method(
            "class A { void m() { for (Foo f : fs) {} for (var g : gs) {} a.forEach(x -> 1); b.forEach((p, q) -> 1); c.forEach((Bar r) -> 1); } }",
        );
        let got: Vec<(&str, Option<&str>)> = m
            .locals
            .iter()
            .map(|l| (l.name.as_str(), l.type_name.as_deref()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("f", Some("Foo")),
                ("g", None),
                ("x", None),
                ("p", None),
                ("q", None),
                ("r", Some("Bar"))
            ]
        );
    }

    #[test]
    fn call_receivers() {
        let src = "class A { void m() {\n repo.save(o);\n this.mapper.toDto(o);\n save(o);\n super.init();\n a.b().c();\n new OrderCreated(id);\n list.forEach(x -> repo.save(x));\n Runnable r = Foo::bar;\n} }";
        let m = method(src);

        let c = call(&m, "save", |c| {
            c.receiver == Receiver::Name("repo".into()) && !c.in_lambda
        });
        assert_eq!((c.arg_count, c.line, c.kind), (1, 2, CallKind::Method));
        call(&m, "toDto", |c| {
            c.receiver == Receiver::ThisField("mapper".into())
        });
        call(&m, "save", |c| c.receiver == Receiver::None);
        call(&m, "init", |c| c.receiver == Receiver::Super);

        let c = call(&m, "c", |_| true);
        match &c.receiver {
            Receiver::Call(inner) => {
                assert_eq!(inner.name, "b");
                assert_eq!(inner.receiver, Receiver::Name("a".into()));
            }
            other => panic!("unexpected receiver {other:?}"),
        }

        let c = call(&m, "<init>", |_| true);
        assert_eq!(c.kind, CallKind::Constructor);
        assert_eq!(c.receiver, Receiver::Name("OrderCreated".into()));
        assert_eq!(c.arg_count, 1);

        assert!(call(&m, "save", |c| c.in_lambda).in_lambda);
        assert!(!call(&m, "forEach", |_| true).in_lambda);

        let c = call(&m, "bar", |_| true);
        assert_eq!(c.kind, CallKind::MethodRef);
        assert_eq!(c.receiver, Receiver::Name("Foo".into()));
        assert_eq!(c.arg_count, 0);
    }

    #[test]
    fn syntax_error_keeps_parsable_methods() {
        let t = first_type("class A { void ok() { x(); } void broken( { }");
        assert!(t.methods.iter().any(|m| m.name == "ok"));
    }

    #[test]
    fn garbage_does_not_panic() {
        let _ = parse_java("A.java", "}}} class { @@@ (((");
    }
}
