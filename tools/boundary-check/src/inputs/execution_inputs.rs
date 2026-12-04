//! External inputs for the execution split measurements and monotonic baseline.
use std::{collections::BTreeMap, path::Path};

use super::{command, manifests, source_files, Inputs};
use crate::config::{diagnostic, Code, Diagnostic};

pub fn read_at_revision(root: &Path, revision: &str, file: &str) -> Result<Option<String>, String> {
    let commit = command(
        root,
        "git",
        &["rev-parse", "--verify", "--end-of-options", revision],
    )?;
    let commit = String::from_utf8(commit).map_err(|error| error.to_string())?;
    let commit = commit.trim();
    if command(root, "git", &["ls-tree", "--name-only", commit, "--", file])?.is_empty() {
        return Ok(None);
    }
    let text = command(root, "git", &["show", &format!("{commit}:{file}")])?;
    String::from_utf8(text)
        .map(Some)
        .map_err(|error| error.to_string())
}

impl Inputs {
    pub fn read_execution_sources(root: &Path) -> Result<Self, String> {
        let (paths, files) = source_files::read(root)?;
        let manifests = manifests(&files)?;
        Ok(Self {
            files,
            paths,
            manifests,
            graphs: BTreeMap::new(),
            config: toml::Value::Table(toml::Table::new()),
        })
    }
}

pub fn check_coupling(repository: &Path) -> Vec<Diagnostic> {
    const MEASURES: &str = "plans/query-split/execution-domains";
    let python = if cfg!(windows) { "python" } else { "python3" };
    match command(
        repository,
        python,
        &[
            "scripts/query_split/module_coupling.py",
            "check",
            "workspaces/worth-query/crates",
            &format!("{MEASURES}/coupling-baseline.json"),
            "--domains",
            &format!("{MEASURES}/domain-order.json"),
        ],
    ) {
        Ok(_) => Vec::new(),
        Err(detail) => vec![diagnostic(
            Code::ExecutionBoundary,
            "execution domain coupling",
            detail,
        )],
    }
}
