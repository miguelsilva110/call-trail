use crate::model::{EntryPoint, Link, MethodInfo};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModuleGraph {
    pub methods: Vec<MethodInfo>,
    pub links: Vec<Link>,
    pub entry_points: Vec<EntryPoint>,
}

pub trait LanguageModule: Send + Sync {
    fn handles(&self, path: &str) -> bool;
    /// Methods in one file.
    fn outline(&self, path: &str, text: &str) -> Vec<MethodInfo>;
    /// `(path, text)` of every handled head file.
    fn graph(&self, files: &[(String, String)]) -> ModuleGraph;
}
