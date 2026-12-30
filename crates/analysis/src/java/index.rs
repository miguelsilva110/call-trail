use std::collections::{BTreeSet, HashMap};

use super::parse::{JavaFile, JavaMethod, TypeDecl, TypeKind, method_id};
use crate::model::MethodId;

const MAX_DEPTH: usize = 16;

pub struct Index<'a> {
    types: HashMap<&'a str, (&'a JavaFile, &'a TypeDecl)>,
    methods: HashMap<MethodId, (&'a JavaFile, &'a TypeDecl, &'a JavaMethod)>,
    subtypes: HashMap<String, Vec<String>>,
}

impl<'a> Index<'a> {
    pub fn build(files: &'a [JavaFile]) -> Index<'a> {
        let mut idx = Index {
            types: HashMap::new(),
            methods: HashMap::new(),
            subtypes: HashMap::new(),
        };
        for file in files {
            for t in &file.types {
                idx.types.insert(t.fqcn.as_str(), (file, t));
                for m in &t.methods {
                    idx.methods.insert(method_id(&t.fqcn, m), (file, t, m));
                }
            }
        }
        let mut subtypes: HashMap<String, Vec<String>> = HashMap::new();
        for file in files {
            for t in &file.types {
                for parent in t.extends.iter().chain(&t.implements) {
                    if let Some(p) = idx.resolve_type(parent, file, t) {
                        subtypes.entry(p).or_default().push(t.fqcn.clone());
                    }
                }
            }
        }
        idx.subtypes = subtypes;
        idx
    }

    pub fn type_decl(&self, fqcn: &str) -> Option<(&'a JavaFile, &'a TypeDecl)> {
        self.types.get(fqcn).copied()
    }

    pub fn method(&self, id: &str) -> Option<(&'a JavaFile, &'a TypeDecl, &'a JavaMethod)> {
        self.methods.get(id).copied()
    }

    pub fn kind(&self, fqcn: &str) -> Option<(TypeKind, bool)> {
        self.types.get(fqcn).map(|(_, t)| (t.kind, t.is_abstract))
    }

    /// Resolves a type name as written in `file`, inside `current`, to a type of the repo.
    pub fn resolve_type(&self, name: &str, file: &JavaFile, current: &TypeDecl) -> Option<String> {
        if name.is_empty() || name.ends_with(']') {
            return None;
        }
        let known = |c: String| self.types.contains_key(c.as_str()).then_some(c);

        let mut p = current.fqcn.as_str();
        while p.len() > file.package.len() {
            if let Some(c) = known(format!("{p}.{name}")) {
                return Some(c);
            }
            match p.rsplit_once('.') {
                Some((outer, _)) => p = outer,
                None => break,
            }
        }

        let first = name.split('.').next().unwrap_or(name);
        let rest = &name[first.len()..];
        for imp in file.imports.iter().filter(|i| !i.wildcard && !i.is_static) {
            if imp.path.rsplit('.').next() == Some(first)
                && let Some(c) = known(format!("{}{rest}", imp.path))
            {
                return Some(c);
            }
        }

        let same_package = if file.package.is_empty() {
            name.to_string()
        } else {
            format!("{}.{name}", file.package)
        };
        if let Some(c) = known(same_package) {
            return Some(c);
        }

        for imp in file.imports.iter().filter(|i| i.wildcard && !i.is_static) {
            if let Some(c) = known(format!("{}.{name}", imp.path)) {
                return Some(c);
            }
        }

        known(name.to_string())
    }

    fn parents(&self, fqcn: &str) -> Vec<String> {
        let Some((file, decl)) = self.type_decl(fqcn) else {
            return Vec::new();
        };
        decl.extends
            .iter()
            .chain(&decl.implements)
            .filter_map(|p| self.resolve_type(p, file, decl))
            .collect()
    }

    /// The superclass of a class, if it is in the repo.
    pub fn superclass(&self, fqcn: &str) -> Option<String> {
        let (file, decl) = self.type_decl(fqcn)?;
        if decl.kind != TypeKind::Class {
            return None;
        }
        self.resolve_type(decl.extends.first()?, file, decl)
    }

    /// Methods declared by the type itself.
    pub fn declared(&self, fqcn: &str, name: &str, arg_count: Option<usize>) -> Vec<MethodId> {
        let Some((_, decl)) = self.type_decl(fqcn) else {
            return Vec::new();
        };
        decl.methods
            .iter()
            .filter(|m| m.name == name && arg_count.is_none_or(|n| m.params.len() == n))
            .map(|m| method_id(&decl.fqcn, m))
            .collect()
    }

    /// Matches in the type, or else in the nearest parent that declares one.
    pub fn methods_named(&self, fqcn: &str, name: &str, arg_count: Option<usize>) -> Vec<MethodId> {
        self.methods_named_at(fqcn, name, arg_count, 0)
    }

    fn methods_named_at(
        &self,
        fqcn: &str,
        name: &str,
        arg_count: Option<usize>,
        depth: usize,
    ) -> Vec<MethodId> {
        if depth > MAX_DEPTH {
            return Vec::new();
        }
        let own = self.declared(fqcn, name, arg_count);
        if !own.is_empty() {
            return own;
        }
        for p in self.parents(fqcn) {
            let found = self.methods_named_at(&p, name, arg_count, depth + 1);
            if !found.is_empty() {
                return found;
            }
        }
        Vec::new()
    }

    /// Transitive subtypes that are neither interfaces nor abstract.
    pub fn implementations(&self, fqcn: &str) -> Vec<String> {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut stack = vec![fqcn.to_string()];
        while let Some(t) = stack.pop() {
            for sub in self.subtypes.get(&t).into_iter().flatten() {
                if seen.insert(sub.clone()) {
                    stack.push(sub.clone());
                }
            }
        }
        seen.into_iter()
            .filter(|t| {
                matches!(self.kind(t), Some((k, false)) if k != TypeKind::Interface && k != TypeKind::Annotation)
            })
            .collect()
    }

    /// `Some(None)` means the field exists but its type is outside the repo.
    pub fn find_field(&self, fqcn: &str, name: &str) -> Option<Option<String>> {
        self.find_field_at(fqcn, name, 0)
    }

    fn find_field_at(&self, fqcn: &str, name: &str, depth: usize) -> Option<Option<String>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let (file, decl) = self.type_decl(fqcn)?;
        if let Some(f) = decl.fields.iter().find(|f| f.name == name) {
            return Some(self.resolve_type(&f.type_name, file, decl));
        }
        for p in self.parents(fqcn) {
            if let Some(found) = self.find_field_at(&p, name, depth + 1) {
                return Some(found);
            }
        }
        None
    }

    /// Enclosing types of a nested type, innermost first.
    pub fn outer_types(&self, fqcn: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut p = fqcn;
        while let Some((outer, _)) = p.rsplit_once('.') {
            if self.types.contains_key(outer) {
                out.push(outer.to_string());
            }
            p = outer;
        }
        out
    }
}
