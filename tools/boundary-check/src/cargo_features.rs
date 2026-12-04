//! Approved product builds and their Cargo feature wiring.
use crate::config::{diagnostic, governed, under, Code, Diagnostic};
use std::collections::BTreeSet;
use toml::Value;

const HOST: &str = "workspaces/worth-query/crates/worth-query-host";
const DECL: &str = "workspaces/worth-query/crates/worth-query-decl";
const MACROS: &str = "workspaces/worth-query/crates/worth-query-macros";
const NAMING: &str = "persistent-naming";
const SCHEDULES: &str = "schedules";
const ARCHIVE: &str = "worth-query-package-archive";
const HOST_CORE: &[&str] = &[
    "blobs",
    "directory-home",
    "multikey-indexes",
    "rebac",
    "semantic-git",
    "signal",
];
const HOST_OPTIONAL: &[(&str, &[&str])] = &[
    ("archives", &["dep:worth-query-package-archive"]),
    ("external-effects", &[]),
    ("gestures-undo", &[]),
    (NAMING, &["worth-query-macros/persistent-naming"]),
    ("remote-sessions", &[]),
    (SCHEDULES, &["worth-query-macros/schedules"]),
    ("workflows", &[]),
];

type ProductFeatures = Vec<(&'static str, Vec<&'static str>)>;

fn approved_query_features(directory: &str) -> Option<ProductFeatures> {
    let options: &[(&str, &[&str])] = match directory {
        HOST => HOST_OPTIONAL,
        DECL => &[(NAMING, &["worth-query-macros/persistent-naming"])],
        MACROS => &[(NAMING, &[]), (SCHEDULES, &[])],
        _ => return None,
    };
    let mut features = vec![
        ("default", vec!["full"]),
        ("full", options.iter().map(|(name, _)| *name).collect()),
    ];
    features.extend(options.iter().map(|(name, edges)| (*name, edges.to_vec())));
    if directory == HOST {
        features.extend(HOST_CORE.iter().map(|name| (*name, Vec::new())));
        features[1].1.extend_from_slice(HOST_CORE);
    }
    Some(features)
}

pub fn predicate_allowed(path: &str, name: &str) -> bool {
    if under(path, HOST) {
        return HOST_OPTIONAL.iter().any(|(feature, _)| *feature == name);
    }
    if under(path, DECL) {
        return name == NAMING;
    }
    if under(path, MACROS) {
        return [NAMING, SCHEDULES].contains(&name);
    }
    signal_feature(path, name)
}

fn signal_feature(path: &str, name: &str) -> bool {
    ((under(path, "crates/worth-signal") || under(path, "crates/worth-signal-wasm"))
        && [
            "default",
            "profile-compact",
            "profile-standard",
            "profile-extended",
        ]
        .contains(&name))
        || under(path, "crates/worth-signal") && name == "test-peak-allocation"
}

pub fn manifest_features(path: &str, value: &Value, owned: &BTreeSet<String>) -> Vec<Diagnostic> {
    if !governed(path) {
        return Vec::new();
    }
    let features = value.get("features").and_then(Value::as_table);
    let directory = path.trim_end_matches("/Cargo.toml");
    let approved = approved_query_features(directory);
    let approved_table = match approved {
        Some(expected) => features.is_some_and(|table| {
            table.len() == expected.len()
                && expected.iter().all(|(name, edges)| {
                    table
                        .get(*name)
                        .and_then(Value::as_array)
                        .is_some_and(|actual| {
                            actual.len() == edges.len()
                                && edges.iter().all(|edge| {
                                    actual.iter().any(|item| item.as_str() == Some(edge))
                                })
                        })
                })
        }),
        None => features.is_none_or(|table| {
            !table.is_empty() && table.keys().all(|name| signal_feature(path, name))
        }),
    };
    let mut out = Vec::new();
    if !approved_table {
        out.push(diagnostic(
            Code::OneBuild,
            path,
            "features table differs from approved product features",
        ));
    }
    inspect(path, value, owned, &mut out);
    out
}

fn inspect(path: &str, value: &Value, owned: &BTreeSet<String>, out: &mut Vec<Diagnostic>) {
    match value {
        Value::Table(table) => {
            for (key, value) in table {
                if ["dependencies", "dev-dependencies", "build-dependencies"]
                    .contains(&key.as_str())
                    && let Some(deps) = value.as_table()
                {
                    for (alias, dep) in deps {
                        check_dependency(path, alias, dep, owned, out);
                    }
                }
                if key == "required-features"
                    && value.as_array().is_some_and(|features| {
                        features
                            .iter()
                            .any(|feature| !signal_feature(path, feature.as_str().unwrap_or("")))
                    })
                {
                    out.push(diagnostic(
                        Code::OneBuild,
                        path,
                        "one build forbids required-features",
                    ));
                }
                inspect(path, value, owned, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                inspect(path, item, owned, out);
            }
        }
        _ => {}
    }
}

fn check_dependency(
    path: &str,
    alias: &str,
    dep: &Value,
    owned: &BTreeSet<String>,
    out: &mut Vec<Diagnostic>,
) {
    let directory = path.trim_end_matches("/Cargo.toml");
    let package = dep.get("package").and_then(Value::as_str).unwrap_or(alias);
    let optional = dep.get("optional").and_then(Value::as_bool) == Some(true);
    let omit_defaults = dep.get("default-features").and_then(Value::as_bool) == Some(false);
    let archive_edge = directory == HOST && alias == ARCHIVE && package == ARCHIVE;
    let macro_edge =
        [HOST, DECL].contains(&directory) && alias == "worth-query-macros" && package == alias;
    let signal_edge = ["crates/worth-signal-wasm", "crates/worth-court-signal-wasm"]
        .contains(&directory)
        && alias == "worth-signal"
        && package == alias;
    if (dep.get("features").is_some() && owned.contains(package))
        || optional != archive_edge
        || (omit_defaults != macro_edge && !signal_edge && owned.contains(package))
    {
        out.push(diagnostic(
            Code::OneBuild,
            path,
            format!("dependency `{alias}` differs from approved product feature wiring"),
        ));
    }
}

#[cfg(test)]
mod tests;
