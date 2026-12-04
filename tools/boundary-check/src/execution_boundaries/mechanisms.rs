//! Local syntax evidence for execution module splits, erasure, re-exports and shims.
use std::collections::BTreeMap;

use crate::lexical::{tokens, Token};
use syn::{Expr, Item, Stmt, UseTree, Visibility};

use super::ExecutionSource;

pub(super) fn split_modules(sources: &[ExecutionSource<'_>]) -> Vec<String> {
    let mut owners: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for source in sources.iter().filter(|source| {
        matches!(
            source.relative,
            "src/lib.rs"
                | "src/domain_computation.rs"
                | "src/domain_computation/mod.rs"
                | "src/primary_graph.rs"
                | "src/primary_graph/mod.rs"
                | "src/domain_computation/primary_graph.rs"
                | "src/domain_computation/primary_graph/mod.rs"
        )
    }) {
        let Ok(file) = syn::parse_file(source.text) else {
            continue;
        };
        let scope = source
            .relative
            .trim_end_matches("/mod.rs")
            .trim_end_matches(".rs");
        record_modules(&file.items, scope, source.package, &mut owners);
    }
    owners
        .into_iter()
        .filter_map(|(name, mut packages)| {
            packages.sort_unstable();
            packages.dedup();
            (packages.len() > 1).then(|| format!("{name} appears in {}", packages.join(", ")))
        })
        .collect()
}

fn record_modules<'a>(
    items: &[Item],
    scope: &str,
    package: &'a str,
    owners: &mut BTreeMap<String, Vec<&'a str>>,
) {
    for item in items {
        let Item::Mod(module) = item else { continue };
        let name = module.ident.to_string();
        if name == "domain_computation"
            || name == "primary_graph"
            || scope.ends_with("primary_graph")
        {
            let logical_scope = if name == "primary_graph" {
                "src"
            } else {
                scope
            };
            owners
                .entry(format!("{logical_scope}/{name}"))
                .or_default()
                .push(package);
        }
        if let Some((_, children)) = &module.content {
            if name == "domain_computation" || name == "primary_graph" {
                record_modules(children, &format!("src/{name}"), package, owners);
            }
        }
    }
}

pub(super) fn erasures(stream: &[Token<'_>]) -> Vec<String> {
    stream
        .iter()
        .enumerate()
        .filter_map(|(i, token)| {
            let word = token.text;
            let erased_bound = word == "Any" && {
                let mut index = i;
                while index >= 3 && stream[index - 1].text == ":" && stream[index - 2].text == ":" {
                    index -= 3;
                }
                index > 0 && stream[index - 1].text == "dyn"
            };
            (erased_bound || word.starts_with("downcast") || word == "outer_application_any")
                .then(|| format!("{word} at byte {}", token.start))
        })
        .collect()
}

pub(super) fn is_facade(source: &ExecutionSource<'_>, facade: &str) -> bool {
    source.package == facade
}

pub(super) fn exports(
    tree: &UseTree,
    prefix: &mut Vec<String>,
    visit: &mut impl FnMut(&[String], bool, Option<String>),
) {
    match tree {
        UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            exports(&path.tree, prefix, visit);
            prefix.pop();
        }
        UseTree::Group(group) => {
            for item in &group.items {
                exports(item, prefix, visit);
            }
        }
        UseTree::Glob(_) => visit(prefix, true, None),
        UseTree::Name(name) => {
            let name = name.ident.to_string();
            if name == "self" {
                visit(prefix, false, None);
            } else {
                prefix.push(name);
                visit(prefix, false, None);
                prefix.pop();
            }
        }
        UseTree::Rename(rename) => {
            let name = rename.ident.to_string();
            if name != "self" {
                prefix.push(name.clone());
            }
            visit(prefix, false, Some(rename.rename.to_string()));
            if name != "self" {
                prefix.pop();
            }
        }
    }
}

pub(super) fn compatibility_name(name: &str) -> bool {
    if name.starts_with("Old") || name.starts_with("Deprecated") || name.starts_with("Legacy") {
        return true;
    }
    let name = name.to_ascii_lowercase();
    name.contains("shim")
        || name.contains("compatibility")
        || name
            .split('_')
            .any(|word| matches!(word, "compat" | "legacy"))
}

pub(super) fn is_public(vis: &Visibility) -> bool {
    matches!(vis, Visibility::Public(_))
}

pub(super) fn forwarded_call<'a>(block: &'a syn::Block, name: &str) -> Option<&'a Expr> {
    let [Stmt::Expr(expr, semicolon)] = block.stmts.as_slice() else {
        return None;
    };
    let mut expr = match expr {
        Expr::Return(ret) => ret.expr.as_deref()?,
        expr if semicolon.is_none() => expr,
        _ => return None,
    };
    loop {
        expr = match expr {
            Expr::Await(awaited) => &awaited.base,
            Expr::Paren(parens) => &parens.expr,
            Expr::Group(group) => &group.expr,
            _ => break,
        };
    }
    match expr {
        Expr::MethodCall(call) if call.method == name => Some(&call.receiver),
        Expr::Call(call)
            if matches!(&*call.func, Expr::Path(path)
            if path.path.segments.len() > 1 && path.path.segments.last().is_some_and(|part| part.ident == name)) =>
        {
            Some(&call.func)
        }
        _ => None,
    }
}

pub(super) fn feature_identifiers(
    text: &str,
    patterns: &[String],
    allow: &[String],
) -> Vec<String> {
    tokens(text)
        .iter()
        .filter_map(|token| {
            let name = token.text;
            let feature_name = name.strip_prefix("WorthQuery").unwrap_or(name);
            if !name.chars().all(|c| c.is_alphanumeric() || c == '_')
                || allow.iter().any(|allowed| allowed == name)
            {
                return None;
            }
            patterns
                .iter()
                .any(|pattern| match pattern.strip_prefix('*') {
                    Some(fragment) if fragment.ends_with('*') => {
                        name.contains(fragment.trim_end_matches('*'))
                    }
                    Some(suffix) => name.ends_with(suffix),
                    None if pattern.ends_with('*') => {
                        feature_name.starts_with(pattern.trim_end_matches('*'))
                    }
                    None => name == pattern,
                })
                .then(|| format!("{name} at byte {}", token.start))
        })
        .collect()
}
