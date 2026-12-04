//! Query runtime downcast inventory and monotonic site policy.
mod site;
#[cfg(test)]
mod tests;

use std::{collections::BTreeSet, path::Path};

use crate::{
    config::{diagnostic, Code, Diagnostic},
    inputs::{read_at_revision, Inputs},
    runtime_courts::test_scopes,
};
use site::Site;

const PATH: &str = "tools/boundary-check/config/downcast-sites.toml";
const QUERY: &str = "workspaces/worth-query/crates/";

struct Allowlist {
    sites: Vec<Exception>,
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct Exception {
    path: String,
    site: String,
    owner: String,
    reason: String,
}

impl Allowlist {
    fn parse(text: &str) -> Result<Self, String> {
        let document: toml::Table = toml::from_str(text).map_err(|err| format!("{PATH}: {err}"))?;
        let entries = document
            .get("sites")
            .and_then(toml::Value::as_array)
            .filter(|_| document.len() == 1)
            .ok_or_else(|| format!("{PATH}: expected a sites array"))?;
        let mut sites = Vec::new();
        let mut identities = BTreeSet::new();
        for entry in entries {
            let entry = entry
                .as_table()
                .filter(|entry| entry.len() == 4)
                .ok_or_else(|| format!("{PATH}: expected path, site, owner and reason"))?;
            let field = |name| {
                entry
                    .get(name)
                    .and_then(toml::Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .map(str::to_owned)
                    .ok_or_else(|| format!("{PATH}: missing or empty {name}"))
            };
            let exception = Exception {
                path: field("path")?,
                site: field("site")?,
                owner: field("owner")?,
                reason: field("reason")?,
            };
            if !production_path(&exception.path)
                || !identities.insert((exception.path.clone(), exception.site.clone()))
            {
                return Err(format!(
                    "{PATH}: invalid or duplicate site {} {}",
                    exception.path, exception.site
                ));
            }
            sites.push(exception);
        }
        let list = Self { sites };
        Ok(list)
    }

    fn check(&self, sites: &[Site<'_>]) -> Vec<Diagnostic> {
        let mut recorded: BTreeSet<_> = self
            .sites
            .iter()
            .map(|entry| (entry.path.as_str(), entry.site.as_str()))
            .collect();
        let mut errors = Vec::new();
        for site in sites {
            let recorded = recorded.remove(&(site.path, site.identity.as_str()));
            if let Some(panic) = site.panic {
                errors.push(violation(
                    &site.location(),
                    format!("runtime downcast followed by {panic}; return a typed refusal"),
                ));
            } else if !recorded {
                errors.push(violation(
                    &site.location(),
                    format!("unlisted runtime downcast: {}", site.identity),
                ));
            }
        }
        for (path, identity) in recorded {
            errors.push(violation(
                path,
                format!("resolved runtime downcast must be removed from {PATH}: {identity}"),
            ));
        }
        errors
    }

    fn regressions(&self, previous: &Self) -> Vec<Diagnostic> {
        let old: BTreeSet<_> = previous.sites.iter().collect();
        self.sites
            .iter()
            .filter(|entry| !old.contains(entry))
            .map(|entry| {
                violation(
                    &entry.path,
                    format!(
                        "{PATH} cannot grow or replace a recorded entry: {}",
                        entry.site
                    ),
                )
            })
            .collect()
    }
}

fn violation(subject: &str, message: impl Into<String>) -> Diagnostic {
    diagnostic(Code::ExecutionBoundary, subject, message)
}

fn production_path(path: &str) -> bool {
    let Some((package, file)) = path
        .strip_prefix(QUERY)
        .and_then(|path| path.split_once('/'))
    else {
        return false;
    };
    !package
        .split('-')
        .any(|part| matches!(part, "court" | "testkit"))
        && !matches!(file.split('/').next(), Some("tests" | "benches"))
        && file.ends_with(".rs")
        && !file.split('/').any(|part| part.contains("_for_test"))
}

fn inventory(input: &Inputs) -> Vec<Site<'_>> {
    let production = |path: &str| {
        if !production_path(path) {
            return false;
        }
        // Nested fixture packages are outside the direct Query crate inventory.
        let crate_root = QUERY.len() + path[QUERY.len()..].find('/').expect("admitted crate path");
        let mut directory = path;
        while let Some((parent, _)) = directory.rsplit_once('/') {
            if parent.len() == crate_root {
                return true;
            }
            if input
                .manifests
                .contains_key(&format!("{parent}/Cargo.toml"))
            {
                return false;
            }
            directory = parent;
        }
        false
    };
    let test = test_scopes(input, production);
    input
        .files
        .iter()
        .filter(|(path, text)| text.contains("downcast") && production(path))
        .flat_map(|(path, text)| site::scan(path, text, test.get(path).map_or(&[], Vec::as_slice)))
        .collect()
}

pub fn check(
    input: &Inputs,
    repository: &Path,
    previous_revision: Option<&str>,
) -> Vec<Diagnostic> {
    let check = || -> Result<_, String> {
        let allowlist = Allowlist::parse(
            input
                .files
                .get(PATH)
                .ok_or_else(|| format!("missing {PATH}"))?,
        )?;
        let mut errors = allowlist.check(&inventory(input));
        if let Some(revision) = previous_revision
            && let Some(previous) = read_at_revision(repository, revision, PATH)?
        {
            errors.extend(allowlist.regressions(&Allowlist::parse(&previous)?));
        }
        Ok(errors)
    };
    check().unwrap_or_else(|error| vec![diagnostic(Code::InputFailure, PATH, error)])
}
