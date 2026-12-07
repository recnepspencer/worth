//! The Store executor seal: Store I/O waits in its blocking executor.
//!
//! Two fences hold the Phase S1-A boundary. `worth-store` sources may name
//! `worth_signal` only in the residual files the seal lists, and the package
//! may depend on `worth-signal` only while such a residual remains. Within
//! the Store workspace `.try_lock()` is refused outright except in listed
//! files that predate the executor, each pinned to its exact count; the list
//! only shrinks, and the executor itself can never be listed.
use crate::{
    config::{diagnostic, string, strings, table, under, Code, Diagnostic, CONFIG},
    inputs::Inputs,
    lexical::tokens,
};
use std::collections::{BTreeMap, BTreeSet};

const SEAL: &str = "store-executor-seal.toml";

pub fn check(input: &Inputs) -> Vec<Diagnostic> {
    let path = format!("{CONFIG}{SEAL}");
    let Some(text) = input.files.get(&path) else {
        return Vec::new();
    };
    let seal: toml::Value = match toml::from_str(text) {
        Ok(seal) => seal,
        Err(error) => return vec![diagnostic(Code::StoreExecutor, &path, error.to_string())],
    };
    let mut violations = signal_residue(input, &seal);
    violations.extend(try_lock_residue(input, &seal));
    violations
}

fn signal_residue(input: &Inputs, seal: &toml::Value) -> Vec<Diagnostic> {
    let Some(signal) = seal.get("signal") else {
        return Vec::new();
    };
    let root = string(signal, "source_root");
    let allowed = strings(signal, "residual_sources");
    let mut unseen: BTreeSet<&str> = allowed.iter().map(String::as_str).collect();
    let mut violations = Vec::new();
    for (path, source) in rust_sources(input, root) {
        let names = tokens(source)
            .iter()
            .any(|token| token.text == "worth_signal");
        let listed = unseen.remove(path);
        if names && !listed {
            violations.push(diagnostic(
                Code::StoreExecutor,
                path,
                "worth-store must not name worth_signal outside the seal's residual sources",
            ));
        } else if listed && !names {
            violations.push(diagnostic(
                Code::StoreExecutor,
                path,
                "residual source no longer names worth_signal; remove it from the seal",
            ));
        }
    }
    violations.extend(unseen.into_iter().map(|path| {
        diagnostic(
            Code::StoreExecutor,
            path,
            "residual source is not a Rust source under the seal's source root; remove it from the seal",
        )
    }));
    let manifest = string(signal, "manifest");
    let dependency = string(signal, "dependency");
    if allowed.is_empty() && depends_on(input, manifest, dependency) {
        violations.push(diagnostic(
            Code::StoreExecutor,
            manifest,
            format!("no residual source remains, so the package must not depend on {dependency}"),
        ));
    }
    violations
}

fn try_lock_residue(input: &Inputs, seal: &toml::Value) -> Vec<Diagnostic> {
    let Some(rule) = seal.get("try_lock") else {
        return Vec::new();
    };
    let sealed = strings(rule, "sealed_roots");
    let mut allowed = BTreeMap::new();
    let mut violations = Vec::new();
    for entry in table(rule, "allowed") {
        let path = string(entry, "path");
        let count = entry.get("count").and_then(toml::Value::as_integer);
        match count.and_then(|count| usize::try_from(count).ok()) {
            Some(count) if count > 0 && !sealed.iter().any(|root| under(path, root)) => {
                if allowed.insert(path, count).is_some() {
                    violations.push(diagnostic(
                        Code::StoreExecutor,
                        path,
                        "a try_lock allowance names its path more than once; keep one entry",
                    ));
                }
            }
            _ => violations.push(diagnostic(
                Code::StoreExecutor,
                path,
                "a try_lock allowance names a positive count outside the sealed roots",
            )),
        }
    }
    for (path, source) in rust_sources(input, string(rule, "root")) {
        let found = try_lock_calls(source);
        match allowed.remove(path) {
            Some(listed) if found == listed => {}
            Some(listed) if found < listed => violations.push(diagnostic(
                Code::StoreExecutor,
                path,
                format!("try_lock calls fell from {listed} to {found}; shrink the allowance"),
            )),
            _ if found == 0 => {}
            listed => violations.push(diagnostic(
                Code::StoreExecutor,
                path,
                format!(
                    "{found} try_lock calls exceed the {} allowed; wait in the blocking executor",
                    listed.unwrap_or(0)
                ),
            )),
        }
    }
    violations.extend(allowed.into_keys().map(|path| {
        diagnostic(
            Code::StoreExecutor,
            path,
            "allowed try_lock source no longer exists; remove it from the seal",
        )
    }));
    violations
}

fn rust_sources<'a>(input: &'a Inputs, root: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    input
        .files
        .iter()
        .filter(move |(path, _)| !root.is_empty() && path.ends_with(".rs") && under(path, root))
        .map(|(path, source)| (path.as_str(), source.as_str()))
}

fn try_lock_calls(source: &str) -> usize {
    if !source.contains("try_lock") {
        return 0;
    }
    tokens(source)
        .windows(3)
        .filter(|window| {
            window[0].text == "." && window[1].text == "try_lock" && window[2].text == "("
        })
        .count()
}

fn depends_on(input: &Inputs, manifest: &str, dependency: &str) -> bool {
    let Some(manifest) = input.manifests.get(manifest) else {
        return false;
    };
    ["dependencies", "dev-dependencies", "build-dependencies"]
        .iter()
        .filter_map(|section| manifest.get(section).and_then(toml::Value::as_table))
        .any(|section| section.contains_key(dependency))
}

#[cfg(test)]
mod tests;
