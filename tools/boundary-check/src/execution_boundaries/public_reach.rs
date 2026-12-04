//! Bare-public execution declarations with no facade export or external reference.
use std::collections::{BTreeMap, BTreeSet};

use crate::{
    config::Files,
    lexical::{tokens, Token},
};

use super::{
    item_index::{provided_item, resolve, ItemId, Module, Scopes},
    mechanisms::exports,
    ExecutionSource,
};

pub(super) struct Unreachable {
    pub items: Vec<String>,
    pub modules: Vec<String>,
}

pub(super) fn unneeded(
    scopes: &Scopes,
    sources: &[ExecutionSource<'_>],
    files: &Files,
    roots: &[(&str, &str)],
) -> Unreachable {
    let mut facade_items = BTreeSet::new();
    let mut visited = BTreeSet::new();
    for root in scopes
        .keys()
        .filter(|module| module.len() == 2 && module[1] == "facade")
    {
        facade_items.insert(ItemId {
            module: root[..1].to_vec(),
            name: root[1].clone(),
        });
        visit_exports(scopes, root, &mut facade_items, &mut visited);
    }

    let candidates: BTreeMap<_, _> = scopes
        .iter()
        .flat_map(|(module, scope)| {
            let facade_items = &facade_items;
            scope.items.iter().filter_map(move |(name, declaration)| {
                let item = ItemId {
                    module: module.clone(),
                    name: name.clone(),
                };
                (!facade_items.contains(&item)
                    && (declaration.public || !declaration.members.is_empty()))
                .then_some((item, declaration))
            })
        })
        .collect();
    let member_names = candidates
        .values()
        .flat_map(|declaration| declaration.members.iter().map(String::as_str))
        .collect();
    let cross_crate = external_references(scopes, files, sources, roots, &member_names);
    let mut unused = Vec::new();
    for (item, declaration) in candidates {
        let package = &item.module[0];
        if declaration.public && !cross_crate.items.contains(&item) {
            unused.push(item.qualified());
        }
        unused.extend(
            declaration
                .members
                .iter()
                .filter(|member| {
                    !cross_crate
                        .members
                        .get(member.as_str())
                        .is_some_and(|owners| owners.iter().any(|owner| owner != package))
                })
                .map(|member| format!("{}::{member}", item.qualified())),
        );
    }
    let modules = scopes
        .iter()
        .flat_map(|(module, scope)| {
            scope.public_modules.iter().map(move |name| ItemId {
                module: module.clone(),
                name: name.clone(),
            })
        })
        .filter(|id| {
            !facade_items.contains(id)
                && !cross_crate.modules.contains(id)
                && !cross_crate.items.contains(id)
        })
        .map(|id| id.qualified())
        .collect();
    Unreachable {
        items: unused,
        modules,
    }
}

fn visit_exports(
    scopes: &Scopes,
    module: &Module,
    output: &mut BTreeSet<ItemId>,
    visited: &mut BTreeSet<Module>,
) {
    if !visited.insert(module.clone()) {
        return;
    }
    let Some(scope) = scopes.get(module) else {
        return;
    };
    for (name, declaration) in &scope.items {
        if declaration.public {
            output.insert(ItemId {
                module: module.clone(),
                name: name.clone(),
            });
        }
    }
    for name in &scope.public_modules {
        output.insert(ItemId {
            module: module.clone(),
            name: name.clone(),
        });
        let mut child = module.clone();
        child.push(name.clone());
        visit_exports(scopes, &child, output, visited);
    }
    for import in scope.imports.iter().filter(|import| import.public) {
        let Some(target) = resolve(scopes, module, &import.path) else {
            continue;
        };
        if provided_item(scopes, &target).is_some() && !import.glob {
            output.insert(target);
        } else {
            output.insert(target.clone());
            let mut child = target.module;
            child.push(target.name);
            visit_exports(scopes, &child, output, visited);
        }
    }
}

#[derive(Default)]
struct ExternalReferences {
    items: BTreeSet<ItemId>,
    modules: BTreeSet<ItemId>,
    members: BTreeMap<String, BTreeSet<String>>,
}

impl ExternalReferences {
    fn record_path(&mut self, scopes: &Scopes, item: ItemId, glob: bool, public: bool) {
        let mut module = item.module.clone();
        // The declaration's ancestor modules may have carried the external path.
        while module.len() > 1 {
            let name = module.pop().unwrap();
            self.modules.insert(ItemId {
                module: module.clone(),
                name,
            });
        }

        let mut child = item.module.clone();
        child.push(item.name.clone());
        if scopes.contains_key(&child) {
            self.modules.insert(item);
            if public {
                visit_exports(scopes, &child, &mut self.items, &mut BTreeSet::new());
            }
        } else if !glob {
            self.items.insert(item);
        }
    }
}

fn external_references(
    scopes: &Scopes,
    files: &Files,
    sources: &[ExecutionSource<'_>],
    roots: &[(&str, &str)],
    member_names: &BTreeSet<&str>,
) -> ExternalReferences {
    let mut references = ExternalReferences::default();
    let family_sources: BTreeMap<_, _> = sources
        .iter()
        .map(|source| (source.path, super::item_index::module(source)))
        .collect();
    let crate_names: BTreeSet<_> = scopes
        .keys()
        .filter(|key| key.len() == 1)
        .map(|key| key[0].as_str())
        .collect();
    for (path, text) in files.iter().filter(|(path, _)| path.ends_with(".rs")) {
        let outside;
        let module = if let Some(module) = family_sources.get(path.as_str()) {
            module
        } else {
            let root = roots
                .iter()
                .filter(|(_, root)| crate::config::under(path, root))
                .max_by_key(|(_, root)| root.len());
            outside =
                vec![root.map_or_else(|| path.clone(), |(package, _)| package.replace('-', "_"))];
            &outside
        };
        let stream = tokens(text);
        observe_paths(
            &mut references,
            scopes,
            &crate_names,
            module,
            &stream,
            text,
            member_names,
        );
    }
    references
}

fn observe_paths(
    references: &mut ExternalReferences,
    scopes: &Scopes,
    crates: &BTreeSet<&str>,
    module: &Module,
    stream: &[Token<'_>],
    source: &str,
    member_names: &BTreeSet<&str>,
) {
    let owner = &module[0];
    for (index, token) in stream.iter().enumerate() {
        if token.text == "use"
            && let Some(end) = stream[index + 1..].iter().find(|token| token.text == ";")
            && (scopes.contains_key(module)
                || stream[index + 1..]
                    .iter()
                    .take_while(|token| token.start < end.start)
                    .any(|token| crates.contains(token.text)))
            && let Ok(import) = syn::parse_str::<syn::ItemUse>(&source[token.start..end.end])
        {
            exports(&import.tree, &mut Vec::new(), &mut |path, glob, _alias| {
                if let Some(item) = resolve(scopes, module, path)
                    && item.module.first().is_some_and(|package| package != owner)
                {
                    references.record_path(
                        scopes,
                        item,
                        glob,
                        super::mechanisms::is_public(&import.vis),
                    );
                }
            });
        }
        if crates.contains(token.text) && qualified_at(stream, index) {
            let mut end = index;
            while qualified_at(stream, end) {
                end += 3;
            }
            let path: Vec<_> = stream[index..=end]
                .iter()
                .step_by(3)
                .map(|token| token.text.to_owned())
                .collect();
            if let Some(item) = resolve(scopes, module, &path)
                && item.module.first().is_some_and(|package| package != owner)
            {
                references.record_path(scopes, item, false, false);
            }
        }
        // Syntax supplies a member name for method calls and associated paths,
        // but no inferred receiver type. Keep that narrower evidence for members.
        if member_names.contains(token.text)
            && index > 0
            && (stream[index - 1].text == "."
                || index > 1 && stream[index - 1].text == ":" && stream[index - 2].text == ":")
        {
            references
                .members
                .entry(token.text.to_owned())
                .or_default()
                .insert(owner.clone());
        }
    }
}

fn qualified_at(stream: &[Token<'_>], index: usize) -> bool {
    stream.get(index + 3).is_some_and(|end| {
        stream[index + 1].text == ":"
            && stream[index + 2].text == ":"
            && end
                .text
                .chars()
                .next()
                .is_some_and(|c| c.is_alphabetic() || c == '_')
    })
}
