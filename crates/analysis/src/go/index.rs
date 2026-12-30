use std::collections::{HashMap, HashSet};

use super::parse::{GoFile, GoFunc, GoInterface, GoStruct, func_id};

/// A named type in the repo: the directory of its package and its name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyRef {
    pub dir: String,
    pub name: String,
}

pub struct Target<'a> {
    pub id: String,
    pub file: &'a GoFile,
    pub func: &'a GoFunc,
}

pub struct GoIndex<'a> {
    module_path: Option<String>,
    structs: HashMap<(String, String), (&'a GoFile, &'a GoStruct)>,
    ifaces: HashMap<(String, String), (&'a GoFile, &'a GoInterface)>,
    funcs: HashMap<(String, String), Target<'a>>,
    methods: HashMap<(String, String, String), Target<'a>>,
}

pub fn real_dir(file: &GoFile) -> String {
    file.path
        .rsplit_once('/')
        .map(|(d, _)| d.to_string())
        .unwrap_or_default()
}

const MAX_EMBED: usize = 4;

impl<'a> GoIndex<'a> {
    pub fn build(files: &'a [GoFile], module_path: Option<&str>) -> GoIndex<'a> {
        let mut ix = GoIndex {
            module_path: module_path.map(str::to_string),
            structs: HashMap::new(),
            ifaces: HashMap::new(),
            funcs: HashMap::new(),
            methods: HashMap::new(),
        };
        for f in files {
            let dir = real_dir(f);
            for s in &f.structs {
                ix.structs.insert((dir.clone(), s.name.clone()), (f, s));
            }
            for i in &f.interfaces {
                ix.ifaces.insert((dir.clone(), i.name.clone()), (f, i));
            }
            for func in &f.funcs {
                let t = Target {
                    id: func_id(f, func),
                    file: f,
                    func,
                };
                match &func.recv {
                    Some(r) if !r.ty.is_empty() => {
                        ix.methods
                            .insert((dir.clone(), r.ty.clone(), func.name.clone()), t);
                    }
                    Some(_) => {}
                    None => {
                        ix.funcs.insert((dir.clone(), func.name.clone()), t);
                    }
                }
            }
        }
        ix
    }

    /// Directory in the repo that `qualifier` refers to in `file`, if the import is inside the module.
    pub fn import_dir(&self, file: &GoFile, qualifier: &str) -> Option<String> {
        let module = self.module_path.as_deref()?;
        for imp in &file.imports {
            let name = match imp.alias.as_deref() {
                Some("_") | Some(".") => continue,
                Some(a) => a.to_string(),
                None => default_name(&imp.path),
            };
            if name != qualifier {
                continue;
            }
            if imp.path == module {
                return Some(String::new());
            }
            return imp
                .path
                .strip_prefix(module)
                .and_then(|r| r.strip_prefix('/'))
                .map(str::to_string);
        }
        None
    }

    pub fn is_package_qualifier(&self, file: &GoFile, q: &str) -> bool {
        self.import_dir(file, q).is_some()
    }

    pub fn func(&self, dir: &str, name: &str) -> Option<&Target<'a>> {
        self.funcs.get(&(dir.to_string(), name.to_string()))
    }

    /// Resolves a written type (`T` or `pkg.T`) as seen from `file` to a struct or interface in the repo.
    pub fn resolve_ty(&self, file: &GoFile, ty: &str) -> Option<TyRef> {
        if ty.is_empty() {
            return None;
        }
        let (dir, name) = match ty.split_once('.') {
            Some((q, n)) => (self.import_dir(file, q)?, n.to_string()),
            None => (real_dir(file), ty.to_string()),
        };
        let key = (dir.clone(), name.clone());
        (self.structs.contains_key(&key) || self.ifaces.contains_key(&key))
            .then_some(TyRef { dir, name })
    }

    pub fn is_interface(&self, t: &TyRef) -> bool {
        self.ifaces.contains_key(&(t.dir.clone(), t.name.clone()))
    }

    /// Type of field `field` on struct `t`, following embedded structs.
    pub fn field_ty(&self, t: &TyRef, field: &str) -> Option<TyRef> {
        self.field_ty_at(t, field, 0)
    }

    fn field_ty_at(&self, t: &TyRef, field: &str, depth: usize) -> Option<TyRef> {
        if depth > MAX_EMBED {
            return None;
        }
        let (file, s) = self.structs.get(&(t.dir.clone(), t.name.clone()))?;
        if let Some(f) = s.fields.iter().find(|f| f.name == field) {
            return self.resolve_ty(file, &f.ty);
        }
        s.embedded.iter().find_map(|e| {
            let et = self.resolve_ty(file, e)?;
            self.field_ty_at(&et, field, depth + 1)
        })
    }

    /// Written type of a direct field of struct `t`, e.g. `http.ServeMux`.
    pub fn raw_field_ty(&self, t: &TyRef, field: &str) -> Option<String> {
        let (_, s) = self.structs.get(&(t.dir.clone(), t.name.clone()))?;
        s.fields
            .iter()
            .find(|f| f.name == field)
            .map(|f| f.ty.clone())
    }

    /// The method `name` declared on struct `t` or promoted from an embedded struct.
    pub fn method(&self, t: &TyRef, name: &str) -> Option<&Target<'a>> {
        self.method_at(t, name, 0)
    }

    fn method_at(&self, t: &TyRef, name: &str, depth: usize) -> Option<&Target<'a>> {
        if depth > MAX_EMBED {
            return None;
        }
        if let Some(m) = self
            .methods
            .get(&(t.dir.clone(), t.name.clone(), name.to_string()))
        {
            return Some(m);
        }
        let (file, s) = self.structs.get(&(t.dir.clone(), t.name.clone()))?;
        s.embedded.iter().find_map(|e| {
            let et = self.resolve_ty(file, e)?;
            self.method_at(&et, name, depth + 1)
        })
    }

    fn struct_method_names(&self, t: &TyRef, depth: usize, out: &mut HashSet<String>) {
        if depth > MAX_EMBED {
            return;
        }
        for (d, r, n) in self.methods.keys() {
            if d == &t.dir && r == &t.name {
                out.insert(n.clone());
            }
        }
        if let Some((file, s)) = self.structs.get(&(t.dir.clone(), t.name.clone())) {
            for e in &s.embedded {
                if let Some(et) = self.resolve_ty(file, e) {
                    self.struct_method_names(&et, depth + 1, out);
                }
            }
        }
    }

    fn iface_methods(&self, t: &TyRef, depth: usize, out: &mut HashSet<String>) {
        if depth > MAX_EMBED {
            return;
        }
        if let Some((file, i)) = self.ifaces.get(&(t.dir.clone(), t.name.clone())) {
            out.extend(i.methods.iter().cloned());
            for e in &i.embedded {
                if let Some(et) = self.resolve_ty(file, e) {
                    self.iface_methods(&et, depth + 1, out);
                }
            }
        }
    }

    /// Structs whose method set contains every method of the interface. An interface with no
    /// known methods matches nothing.
    pub fn implementers(&self, iface: &TyRef) -> Vec<TyRef> {
        let mut want = HashSet::new();
        self.iface_methods(iface, 0, &mut want);
        if want.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<TyRef> = Vec::new();
        for (dir, name) in self.structs.keys() {
            let t = TyRef {
                dir: dir.clone(),
                name: name.clone(),
            };
            let mut have = HashSet::new();
            self.struct_method_names(&t, 0, &mut have);
            if want.is_subset(&have) {
                out.push(t);
            }
        }
        out.sort_by(|a, b| (&a.dir, &a.name).cmp(&(&b.dir, &b.name)));
        out
    }
}

/// Last path element, skipping a `/vN` major version suffix.
fn default_name(path: &str) -> String {
    let mut parts = path.rsplit('/');
    let last = parts.next().unwrap_or("");
    let is_version =
        last.len() > 1 && last.starts_with('v') && last[1..].chars().all(|c| c.is_ascii_digit());
    if is_version && let Some(prev) = parts.next() {
        return prev.to_string();
    }
    last.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_import_names() {
        assert_eq!(default_name("example.com/shop/store"), "store");
        assert_eq!(default_name("github.com/x/y/v2"), "y");
        assert_eq!(default_name("fmt"), "fmt");
    }
}
