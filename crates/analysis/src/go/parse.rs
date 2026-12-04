use tree_sitter::{Node, Parser};

use crate::model::LineRange;

#[derive(Debug, Clone, PartialEq)]
pub struct GoFile {
    pub path: String,
    pub package: String,
    /// Directory of the file relative to the repo root, or the package name for files in the root.
    pub dir: String,
    pub imports: Vec<GoImport>,
    pub structs: Vec<GoStruct>,
    pub interfaces: Vec<GoInterface>,
    pub funcs: Vec<GoFunc>,
    /// Package-level string constants: `(name, value)`.
    pub consts: Vec<(String, String)>,
    pub is_test: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoImport {
    pub alias: Option<String>,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoField {
    pub name: String,
    pub ty: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoStruct {
    pub name: String,
    pub fields: Vec<GoField>,
    pub embedded: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoInterface {
    pub name: String,
    pub methods: Vec<String>,
    pub embedded: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoParam {
    pub name: String,
    pub ty: String,
}

/// A local variable. `ty` is empty when it is not written; `from_call` then holds the
/// `(package qualifier, function name)` of the call that initialises it.
#[derive(Debug, Clone, PartialEq)]
pub struct GoLocal {
    pub name: String,
    pub ty: String,
    pub from_call: Option<(Option<String>, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GoRecv {
    None,
    Ident(String),
    Selector(Vec<String>),
    Call(Box<GoCall>),
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GoArg {
    Ident(String),
    /// `s.list` is `Selector(["s"], "list")`.
    Selector(Vec<String>, String),
    String(String),
    /// A composite literal of strings, such as `[]string{"a", "b"}`.
    Strings(Vec<String>),
    /// A call used as an argument, such as `logging(h)` or `http.HandlerFunc(h)`.
    Call(Box<GoCall>),
    FuncLit,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoCall {
    pub receiver: GoRecv,
    pub name: String,
    pub line: u32,
    pub in_literal: bool,
    pub args: Vec<GoArg>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoFunc {
    pub name: String,
    pub recv: Option<GoParam>,
    pub params: Vec<GoParam>,
    /// First result type, empty when none.
    pub ret: String,
    pub locals: Vec<GoLocal>,
    pub calls: Vec<GoCall>,
    pub range: LineRange,
}

pub fn func_id(file: &GoFile, f: &GoFunc) -> String {
    match &f.recv {
        Some(r) if !r.ty.is_empty() => format!("{}.{}.{}", file.dir, r.ty, f.name),
        _ => format!("{}.{}", file.dir, f.name),
    }
}

const MAX_CHAIN: usize = 32;

pub fn parse_go(path: &str, text: &str) -> GoFile {
    let mut file = GoFile {
        path: path.to_string(),
        package: String::new(),
        dir: String::new(),
        imports: Vec::new(),
        structs: Vec::new(),
        interfaces: Vec::new(),
        funcs: Vec::new(),
        consts: Vec::new(),
        is_test: path.ends_with("_test.go"),
    };
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_go::LANGUAGE.into())
        .is_ok()
        && let Some(tree) = parser.parse(text, None)
    {
        let cx = Cx { src: text };
        cx.top_level(tree.root_node(), &mut file);
    }
    file.dir = match path.rsplit_once('/') {
        Some((dir, _)) => dir.to_string(),
        None => file.package.clone(),
    };
    file
}

fn kids(n: Node<'_>) -> Vec<Node<'_>> {
    let mut c = n.walk();
    n.children(&mut c).collect()
}

fn line_of(n: Node<'_>) -> u32 {
    n.start_position().row as u32 + 1
}

struct Cx<'a> {
    src: &'a str,
}

impl<'a> Cx<'a> {
    fn text(&self, n: Node<'_>) -> &'a str {
        self.src.get(n.byte_range()).unwrap_or("")
    }

    fn top_level(&self, root: Node<'_>, file: &mut GoFile) {
        for n in kids(root) {
            match n.kind() {
                "package_clause" => {
                    if let Some(id) = kids(n)
                        .into_iter()
                        .find(|k| k.kind() == "package_identifier")
                    {
                        file.package = self.text(id).to_string();
                    }
                }
                "import_declaration" => self.imports(n, &mut file.imports),
                "type_declaration" => {
                    for spec in kids(n) {
                        if matches!(spec.kind(), "type_spec" | "type_alias") {
                            self.type_spec(spec, file);
                        }
                    }
                }
                "const_declaration" => self.consts(n, &mut file.consts),
                "function_declaration" | "method_declaration" => {
                    if let Some(f) = self.func(n) {
                        file.funcs.push(f);
                    }
                }
                _ => {}
            }
        }
    }

    fn imports(&self, n: Node<'_>, out: &mut Vec<GoImport>) {
        let mut stack = vec![n];
        while let Some(n) = stack.pop() {
            if n.kind() == "import_spec" {
                if let Some(p) = n.child_by_field_name("path") {
                    let alias = n
                        .child_by_field_name("name")
                        .map(|a| self.text(a).to_string());
                    out.push(GoImport {
                        alias,
                        path: unquote(self.text(p)),
                    });
                }
            } else {
                stack.extend(kids(n).into_iter().rev());
            }
        }
    }

    fn consts(&self, n: Node<'_>, out: &mut Vec<(String, String)>) {
        for spec in kids(n) {
            if spec.kind() != "const_spec" {
                continue;
            }
            let values: Vec<Node<'_>> = spec
                .child_by_field_name("value")
                .map(|v| v.named_children(&mut v.walk()).collect())
                .unwrap_or_default();
            let mut c = spec.walk();
            for (i, nm) in spec.children_by_field_name("name", &mut c).enumerate() {
                if let Some(v) = values.get(i)
                    && matches!(
                        v.kind(),
                        "interpreted_string_literal" | "raw_string_literal"
                    )
                {
                    out.push((self.text(nm).to_string(), unquote(self.text(*v))));
                }
            }
        }
    }

    fn ty(&self, n: Node<'_>) -> String {
        match n.kind() {
            "type_identifier" | "package_identifier" => self.text(n).to_string(),
            "qualified_type" => {
                let pkg = n.child_by_field_name("package").map(|p| self.text(p));
                let name = n.child_by_field_name("name").map(|p| self.text(p));
                match (pkg, name) {
                    (Some(p), Some(nm)) => format!("{p}.{nm}"),
                    _ => String::new(),
                }
            }
            "pointer_type" | "parenthesized_type" => {
                n.named_child(0).map(|c| self.ty(c)).unwrap_or_default()
            }
            "slice_type" | "array_type" | "implicit_length_array_type" => n
                .child_by_field_name("element")
                .map(|c| self.ty(c))
                .unwrap_or_default(),
            "generic_type" => n
                .child_by_field_name("type")
                .map(|c| self.ty(c))
                .unwrap_or_default(),
            "channel_type" => n
                .child_by_field_name("value")
                .map(|c| self.ty(c))
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn type_spec(&self, spec: Node<'_>, file: &mut GoFile) {
        let (Some(name), Some(ty)) = (
            spec.child_by_field_name("name"),
            spec.child_by_field_name("type"),
        ) else {
            return;
        };
        let name = self.text(name).to_string();
        match ty.kind() {
            "struct_type" => {
                let mut s = GoStruct {
                    name,
                    fields: Vec::new(),
                    embedded: Vec::new(),
                };
                let mut stack = vec![ty];
                while let Some(n) = stack.pop() {
                    if n.kind() == "field_declaration" {
                        let names: Vec<Node<'_>> = {
                            let mut c = n.walk();
                            n.children_by_field_name("name", &mut c).collect()
                        };
                        let fty = n
                            .child_by_field_name("type")
                            .map(|t| self.ty(t))
                            .unwrap_or_default();
                        if names.is_empty() {
                            if !fty.is_empty() {
                                let short = fty.rsplit('.').next().unwrap_or(&fty).to_string();
                                s.fields.push(GoField {
                                    name: short,
                                    ty: fty.clone(),
                                });
                                s.embedded.push(fty);
                            }
                        } else {
                            for nm in names {
                                s.fields.push(GoField {
                                    name: self.text(nm).to_string(),
                                    ty: fty.clone(),
                                });
                            }
                        }
                    } else {
                        stack.extend(kids(n).into_iter().rev());
                    }
                }
                file.structs.push(s);
            }
            "interface_type" => {
                let mut i = GoInterface {
                    name,
                    methods: Vec::new(),
                    embedded: Vec::new(),
                };
                for k in kids(ty) {
                    match k.kind() {
                        "method_elem" | "method_spec" => {
                            if let Some(nm) = k.child_by_field_name("name") {
                                i.methods.push(self.text(nm).to_string());
                            }
                        }
                        "type_elem" => {
                            if let Some(t) = k.named_child(0) {
                                let e = self.ty(t);
                                if !e.is_empty() {
                                    i.embedded.push(e);
                                }
                            }
                        }
                        "type_identifier" | "qualified_type" => {
                            let e = self.ty(k);
                            if !e.is_empty() {
                                i.embedded.push(e);
                            }
                        }
                        _ => {}
                    }
                }
                file.interfaces.push(i);
            }
            _ => {}
        }
    }

    fn params(&self, list: Node<'_>) -> Vec<GoParam> {
        let mut out = Vec::new();
        for p in kids(list) {
            if !matches!(
                p.kind(),
                "parameter_declaration" | "variadic_parameter_declaration"
            ) {
                continue;
            }
            let ty = p
                .child_by_field_name("type")
                .map(|t| self.ty(t))
                .unwrap_or_default();
            let mut c = p.walk();
            for nm in p.children_by_field_name("name", &mut c) {
                out.push(GoParam {
                    name: self.text(nm).to_string(),
                    ty: ty.clone(),
                });
            }
        }
        out
    }

    fn range_start(&self, n: Node<'_>) -> u32 {
        let mut start = n;
        while let Some(prev) = start.prev_sibling() {
            if prev.kind() != "comment" || prev.end_position().row + 1 < start.start_position().row
            {
                break;
            }
            let before = self.src.get(..prev.start_byte()).unwrap_or("");
            let line_start = before.rfind('\n').map_or(0, |i| i + 1);
            if !before.get(line_start..).unwrap_or("").trim().is_empty() {
                break;
            }
            start = prev;
        }
        line_of(start)
    }

    fn func(&self, n: Node<'_>) -> Option<GoFunc> {
        let name = self.text(n.child_by_field_name("name")?).to_string();
        let recv = n
            .child_by_field_name("receiver")
            .and_then(|r| self.params_or_unnamed(r))
            .map(|(nm, ty)| GoParam { name: nm, ty });
        let params = n
            .child_by_field_name("parameters")
            .map(|p| self.params(p))
            .unwrap_or_default();
        let ret = n
            .child_by_field_name("result")
            .map(|r| {
                if r.kind() == "parameter_list" {
                    kids(r)
                        .into_iter()
                        .find_map(|p| p.child_by_field_name("type").map(|t| self.ty(t)))
                        .unwrap_or_default()
                } else {
                    self.ty(r)
                }
            })
            .unwrap_or_default();
        let mut f = GoFunc {
            name,
            recv,
            params,
            ret,
            locals: Vec::new(),
            calls: Vec::new(),
            range: LineRange {
                start: self.range_start(n),
                end: n.end_position().row as u32 + 1,
            },
        };
        if let Some(body) = n.child_by_field_name("body") {
            self.walk_body(body, &mut f);
        }
        Some(f)
    }

    /// The receiver list holds one declaration; the name may be missing.
    fn params_or_unnamed(&self, list: Node<'_>) -> Option<(String, String)> {
        let p = kids(list)
            .into_iter()
            .find(|k| k.kind() == "parameter_declaration")?;
        let ty = self.ty(p.child_by_field_name("type")?);
        let name = p
            .child_by_field_name("name")
            .map(|n| self.text(n).to_string())
            .unwrap_or_default();
        Some((name, ty))
    }

    fn walk_body(&self, root: Node<'_>, f: &mut GoFunc) {
        // explicit stack: deeply nested expressions must not overflow the call stack
        let mut stack = vec![(root, false)];
        while let Some((n, in_lit)) = stack.pop() {
            match n.kind() {
                "call_expression" => {
                    if let Some(c) = self.call(n, in_lit, 0) {
                        f.calls.push(c);
                    }
                }
                "short_var_declaration" => self.short_var(n, &mut f.locals),
                "var_spec" => self.var_spec(n, &mut f.locals),
                "func_literal" => {
                    if let Some(p) = n.child_by_field_name("parameters") {
                        for gp in self.params(p) {
                            f.locals.push(GoLocal {
                                name: gp.name,
                                ty: gp.ty,
                                from_call: None,
                            });
                        }
                    }
                }
                _ => {}
            }
            let inner = in_lit || n.kind() == "func_literal";
            for k in kids(n).into_iter().rev() {
                stack.push((k, inner));
            }
        }
    }

    fn short_var(&self, n: Node<'_>, out: &mut Vec<GoLocal>) {
        let (Some(left), Some(right)) = (
            n.child_by_field_name("left"),
            n.child_by_field_name("right"),
        ) else {
            return;
        };
        let lefts: Vec<Node<'_>> = left.named_children(&mut left.walk()).collect();
        let rights: Vec<Node<'_>> = right.named_children(&mut right.walk()).collect();
        for (i, l) in lefts.iter().enumerate() {
            if l.kind() != "identifier" {
                continue;
            }
            let (ty, from_call) = match (rights.get(i), rights.len() == lefts.len()) {
                (Some(r), true) => self.init_type(*r),
                // `msg, err := c.ReadMessage(...)`: the first name takes the call's value
                _ if rights.len() == 1 && i == 0 => self.init_type(rights[0]),
                _ => (String::new(), None),
            };
            out.push(GoLocal {
                name: self.text(*l).to_string(),
                ty,
                from_call,
            });
        }
    }

    fn var_spec(&self, n: Node<'_>, out: &mut Vec<GoLocal>) {
        let declared = n.child_by_field_name("type").map(|t| self.ty(t));
        let value = n
            .child_by_field_name("value")
            .and_then(|v| v.named_child(0));
        let mut c = n.walk();
        for nm in n.children_by_field_name("name", &mut c) {
            let (ty, from_call) = match (&declared, value) {
                (Some(t), _) => (t.clone(), None),
                (None, Some(v)) => self.init_type(v),
                _ => (String::new(), None),
            };
            out.push(GoLocal {
                name: self.text(nm).to_string(),
                ty,
                from_call,
            });
        }
    }

    /// Type of an initialiser when it is written out, or the call that produces it.
    fn init_type(&self, r: Node<'_>) -> (String, Option<(Option<String>, String)>) {
        let mut r = r;
        if r.kind() == "unary_expression"
            && let Some(o) = r.child_by_field_name("operand")
        {
            r = o;
        }
        match r.kind() {
            "composite_literal" => (
                r.child_by_field_name("type")
                    .map(|t| self.ty(t))
                    .unwrap_or_default(),
                None,
            ),
            "call_expression" => {
                let Some(func) = r.child_by_field_name("function") else {
                    return (String::new(), None);
                };
                match func.kind() {
                    "identifier" if self.text(func) == "new" => {
                        let ty = r
                            .child_by_field_name("arguments")
                            .and_then(|a| a.named_child(0))
                            .map(|t| self.ty(t))
                            .unwrap_or_default();
                        (ty, None)
                    }
                    "identifier" => (String::new(), Some((None, self.text(func).to_string()))),
                    "selector_expression" => {
                        let op = func.child_by_field_name("operand");
                        let field = func.child_by_field_name("field");
                        match (op, field) {
                            (Some(o), Some(fl)) if o.kind() == "identifier" => (
                                String::new(),
                                Some((Some(self.text(o).to_string()), self.text(fl).to_string())),
                            ),
                            // `x.y.F()`: the qualifier is not a package, so it never resolves
                            (_, Some(fl)) => (
                                String::new(),
                                Some((Some("<expr>".to_string()), self.text(fl).to_string())),
                            ),
                            _ => (String::new(), None),
                        }
                    }
                    _ => (String::new(), None),
                }
            }
            _ => (String::new(), None),
        }
    }

    fn call(&self, n: Node<'_>, in_lit: bool, depth: usize) -> Option<GoCall> {
        let mut func = n.child_by_field_name("function")?;
        while matches!(func.kind(), "index_expression" | "parenthesized_expression") {
            func = func
                .child_by_field_name("operand")
                .or_else(|| func.named_child(0))?;
        }
        let (receiver, name_node) = match func.kind() {
            "identifier" => (GoRecv::None, func),
            "selector_expression" => {
                let field = func.child_by_field_name("field")?;
                let op = func.child_by_field_name("operand")?;
                (self.receiver(op, in_lit, depth), field)
            }
            _ => return None,
        };
        let args = n
            .child_by_field_name("arguments")
            .map(|a| {
                a.named_children(&mut a.walk())
                    .map(|x| self.arg(x, in_lit, depth + 1))
                    .collect()
            })
            .unwrap_or_default();
        Some(GoCall {
            receiver,
            name: self.text(name_node).to_string(),
            line: line_of(name_node),
            in_literal: in_lit,
            args,
        })
    }

    fn receiver(&self, op: Node<'_>, in_lit: bool, depth: usize) -> GoRecv {
        if depth > MAX_CHAIN {
            return GoRecv::Unknown;
        }
        match op.kind() {
            "identifier" => GoRecv::Ident(self.text(op).to_string()),
            "selector_expression" => match self.path(op) {
                Some(p) => GoRecv::Selector(p),
                None => GoRecv::Unknown,
            },
            "call_expression" => match self.call(op, in_lit, depth + 1) {
                Some(c) => GoRecv::Call(Box::new(c)),
                None => GoRecv::Unknown,
            },
            "parenthesized_expression" => op
                .named_child(0)
                .map(|c| self.receiver(c, in_lit, depth + 1))
                .unwrap_or(GoRecv::Unknown),
            _ => GoRecv::Unknown,
        }
    }

    /// `a.b.c` as `["a", "b", "c"]`, or `None` when the chain contains anything but names.
    fn path(&self, n: Node<'_>) -> Option<Vec<String>> {
        let mut parts = Vec::new();
        let mut cur = n;
        for _ in 0..=MAX_CHAIN {
            match cur.kind() {
                "identifier" => {
                    parts.push(self.text(cur).to_string());
                    parts.reverse();
                    return Some(parts);
                }
                "selector_expression" => {
                    parts.push(self.text(cur.child_by_field_name("field")?).to_string());
                    cur = cur.child_by_field_name("operand")?;
                }
                _ => return None,
            }
        }
        None
    }

    fn arg(&self, n: Node<'_>, in_lit: bool, depth: usize) -> GoArg {
        if depth > MAX_CHAIN {
            return GoArg::Other;
        }
        match n.kind() {
            "call_expression" => self
                .call(n, in_lit, depth + 1)
                .map(|c| GoArg::Call(Box::new(c)))
                .unwrap_or(GoArg::Other),
            "composite_literal" => {
                let items: Vec<Node<'_>> = n
                    .child_by_field_name("body")
                    .map(|b| b.named_children(&mut b.walk()).collect())
                    .unwrap_or_default();
                let strings: Vec<String> = items
                    .iter()
                    .filter_map(|e| {
                        let v = if e.kind() == "literal_element" {
                            e.named_child(0)?
                        } else {
                            *e
                        };
                        matches!(
                            v.kind(),
                            "interpreted_string_literal" | "raw_string_literal"
                        )
                        .then(|| unquote(self.text(v)))
                    })
                    .collect();
                if !strings.is_empty() && strings.len() == items.len() {
                    GoArg::Strings(strings)
                } else {
                    GoArg::Other
                }
            }
            "identifier" => GoArg::Ident(self.text(n).to_string()),
            "selector_expression" => match (self.path(n), n.child_by_field_name("field")) {
                (Some(mut p), Some(_)) if p.len() >= 2 => {
                    let last = p.pop().unwrap_or_default();
                    GoArg::Selector(p, last)
                }
                _ => GoArg::Other,
            },
            "interpreted_string_literal" | "raw_string_literal" => {
                GoArg::String(unquote(self.text(n)))
            }
            "func_literal" => GoArg::FuncLit,
            _ => GoArg::Other,
        }
    }
}

fn unquote(s: &str) -> String {
    s.trim_matches(|c| c == '"' || c == '`').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn func(src: &str) -> GoFunc {
        parse_go("a.go", src).funcs.remove(0)
    }

    #[test]
    fn parses_package_imports_and_structs() {
        let f = parse_go(
            "internal/orders/svc.go",
            "package orders\nimport (\n  \"fmt\"\n  st \"example.com/shop/internal/store\"\n)\ntype Service struct {\n  store st.Store\n  log, other *Logger\n  Base\n}\ntype Store interface {\n  Save(o Order) error\n  Find(id string) Order\n  io.Reader\n}\n",
        );
        assert_eq!(f.package, "orders");
        assert_eq!(f.dir, "internal/orders");
        assert_eq!(f.imports.len(), 2);
        assert_eq!(f.imports[1].alias.as_deref(), Some("st"));
        assert_eq!(f.imports[1].path, "example.com/shop/internal/store");
        let s = &f.structs[0];
        assert_eq!(s.name, "Service");
        let fields: Vec<(&str, &str)> = s
            .fields
            .iter()
            .map(|x| (x.name.as_str(), x.ty.as_str()))
            .collect();
        assert_eq!(
            fields,
            [
                ("store", "st.Store"),
                ("log", "Logger"),
                ("other", "Logger"),
                ("Base", "Base")
            ]
        );
        assert_eq!(s.embedded, ["Base"]);
        let i = &f.interfaces[0];
        assert_eq!(i.methods, ["Save", "Find"]);
        assert_eq!(i.embedded, ["io.Reader"]);
    }

    #[test]
    fn method_with_pointer_receiver_gets_recv_type() {
        let f = parse_go(
            "svc.go",
            "package orders\nfunc (s *Service) Create(id string, n, m int) error { return nil }\n",
        );
        let m = &f.funcs[0];
        assert_eq!(m.recv.as_ref().map(|r| r.ty.as_str()), Some("Service"));
        assert_eq!(m.recv.as_ref().map(|r| r.name.as_str()), Some("s"));
        let ps: Vec<(&str, &str)> = m
            .params
            .iter()
            .map(|p| (p.name.as_str(), p.ty.as_str()))
            .collect();
        assert_eq!(ps, [("id", "string"), ("n", "int"), ("m", "int")]);
        assert_eq!(m.ret, "error");
    }

    #[test]
    fn records_params_locals_and_calls() {
        let m = func(
            "package p\nfunc F(a A) {\n  b := &B{}\n  c := new(C)\n  var d D\n  e := pkg.NewE()\n  g := NewG()\n  a.Go(b)\n  pkg.Do()\n  helper()\n}\n",
        );
        let l: Vec<(&str, &str)> = m
            .locals
            .iter()
            .map(|x| (x.name.as_str(), x.ty.as_str()))
            .collect();
        assert_eq!(
            l,
            [("b", "B"), ("c", "C"), ("d", "D"), ("e", ""), ("g", "")]
        );
        assert_eq!(
            m.locals[3].from_call,
            Some((Some("pkg".to_string()), "NewE".to_string()))
        );
        assert_eq!(m.locals[4].from_call, Some((None, "NewG".to_string())));
        let names: Vec<(&GoRecv, &str)> = m
            .calls
            .iter()
            .map(|c| (&c.receiver, c.name.as_str()))
            .collect();
        assert!(names.contains(&(&GoRecv::Ident("a".into()), "Go")));
        assert!(names.contains(&(&GoRecv::Ident("pkg".into()), "Do")));
        assert!(names.contains(&(&GoRecv::None, "helper")));
        let go = m.calls.iter().find(|c| c.name == "Go").unwrap();
        assert_eq!(go.args, [GoArg::Ident("b".into())]);
        assert_eq!(go.line, 8);
    }

    #[test]
    fn method_value_and_string_args() {
        let m = func(
            "package p\nfunc F() {\n  mux.HandleFunc(\"GET /orders/{id}\", s.list)\n  mux.Handle(\"/x\", http.HandlerFunc(h))\n  go func() { s.run() }()\n  mux.HandleFunc(\"/y\", func(w http.ResponseWriter, r *http.Request) {})\n}\n",
        );
        let c = m.calls.iter().find(|c| c.name == "HandleFunc").unwrap();
        assert_eq!(
            c.args,
            [
                GoArg::String("GET /orders/{id}".into()),
                GoArg::Selector(vec!["s".into()], "list".into())
            ]
        );
        assert_eq!(c.receiver, GoRecv::Ident("mux".into()));
        assert!(
            m.calls
                .iter()
                .any(|c| matches!(c.args.get(1), Some(GoArg::FuncLit)))
        );
    }

    #[test]
    fn func_literal_calls_are_flagged_in_literal() {
        let m = func("package p\nfunc F(s S) {\n  s.a()\n  go func(x X) { x.b() }(nil)\n}\n");
        let a = m.calls.iter().find(|c| c.name == "a").unwrap();
        let b = m.calls.iter().find(|c| c.name == "b").unwrap();
        assert!(!a.in_literal);
        assert!(b.in_literal);
        assert!(m.locals.iter().any(|l| l.name == "x" && l.ty == "X"));
    }

    #[test]
    fn embedded_struct_and_interface_methods() {
        let f = parse_go(
            "a.go",
            "package p\ntype A struct {\n  *B\n  c C\n}\ntype I interface{ M() }\n",
        );
        assert_eq!(f.structs[0].embedded, ["B"]);
        assert_eq!(f.interfaces[0].methods, ["M"]);
    }

    #[test]
    fn id_for_root_and_nested_dir() {
        let nested = parse_go(
            "internal/orders/svc.go",
            "package orders\nfunc (s *Service) Create() {}\nfunc New() {}\n",
        );
        assert_eq!(
            func_id(&nested, &nested.funcs[0]),
            "internal/orders.Service.Create"
        );
        assert_eq!(func_id(&nested, &nested.funcs[1]), "internal/orders.New");
        let root = parse_go("main.go", "package main\nfunc Run() {}\n");
        assert_eq!(func_id(&root, &root.funcs[0]), "main.Run");
        assert!(parse_go("a_test.go", "package a\n").is_test);
    }

    #[test]
    fn range_includes_doc_comment() {
        let f = parse_go("a.go", "package p\n\n// Doc.\nfunc A() {\n}\n");
        assert_eq!(f.funcs[0].range, LineRange { start: 3, end: 5 });
    }

    #[test]
    fn syntax_error_keeps_parsable_funcs() {
        let f = parse_go(
            "a.go",
            "package p\nfunc ok() {}\nfunc broken( {\nfunc ok2() {}\n",
        );
        assert!(f.funcs.iter().any(|x| x.name == "ok"));
    }

    #[test]
    fn garbage_does_not_panic() {
        let _ = parse_go("a.go", "}}}{{ \u{0} func ( ] type");
        let _ = parse_go("a.go", "");
    }

    #[test]
    fn deep_chain_does_not_overflow() {
        let terms = vec!["\"a\""; 20000].join(" + ");
        let chain = format!("x{}", ".a()".repeat(20000));
        let src = format!("package p\nfunc f() string {{\n{chain}\nreturn {terms}\n}}\n");
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                let f = parse_go("a.go", &src);
                assert!(f.funcs[0].calls.len() > 1000);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
