//! Project observations from the public registry courts into the Quint model.
use serde_json::{Value, json};
use std::path::PathBuf;

pub(super) struct RegistryTrace {
    name: &'static str,
    path: Option<PathBuf>,
    states: Vec<Value>,
}

impl RegistryTrace {
    pub(super) fn new(name: &'static str) -> Self {
        Self {
            name,
            path: std::env::var_os("WORTH_PRINCIPAL_REGISTRY_ITF").map(PathBuf::from),
            states: vec![json!({})],
        }
    }

    pub(super) fn record(&mut self, op: &str, revision: u64, allowed: bool) {
        if self.path.is_some() {
            self.states.push(json!({
                "op": op,
                "revision": { "#bigint": revision.to_string() },
                "allowed": allowed,
            }));
        }
    }

    pub(super) fn emit(self) {
        if let Some(path) = self.path {
            std::fs::create_dir_all(&path).unwrap();
            let trace = json!({ "vars": ["op", "revision", "allowed"], "states": self.states });
            std::fs::write(path.join(format!("{}.itf.json", self.name)), trace.to_string()).unwrap();
        }
    }
}
