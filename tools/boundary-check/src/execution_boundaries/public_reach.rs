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

#[derive(Default)]
pub(super) struct Unreachable {
    pub f7: Vec<String>,
    pub split_pub: Vec<String>,
}

pub(super) fn unneeded(
    scopes: &Scopes,
    sources: &[ExecutionSource<'_>],
    files: &Files,
    roots: &[(&str, &str)],
    consumer_roots: &[Module],
) -> Unreachable {
    let consumer_package = |module: &Module| consumer_roots.iter().any(|root| root[0] == module[0]);
    let internal_facades = scopes
        .keys()
        .filter(|module| module.len() == 2 && module[1] == "facade" && !consumer_package(module));
    // F7 measures the existing split, including re-exports at its composition boundary.
    let f7_facades = exported_items(scopes, internal_facades);
    let consumer_exports = exported_items(scopes, consumer_roots.iter());
    let split_scopes = scopes
        .iter()
        .filter(|(module, _)| !consumer_package(module));
    let member_names = split_scopes
        .clone()
        .flat_map(|(_, scope)| scope.items.values())
        .flat_map(|declaration| declaration.members.iter().map(String::as_str))
        .collect();
    let references = external_references(scopes, files, sources, roots, &member_names);
    let mut unused = Unreachable::default();

    for (module, scope) in split_scopes {
        for (name, declaration) in &scope.items {
            let id = ItemId {
                module: module.clone(),
                name: name.clone(),
            };
            let f7_local = !f7_facades.contains(&id);
            let split_local = !consumer_exports.contains(&id);
            let no_reference = !references.items.contains(&id);
            if declaration.public && no_reference {
                if f7_local && !references.reexports.contains(&id) {
                    unused.f7.push(id.qualified());
                }
                if split_local {
                    unused.split_pub.push(id.qualified());
                }
            }
            if f7_local || split_local {
                for member in &declaration.members {
                    if references.has_external_member(&module[0], member) {
                        continue;
                    }
                    let qualified = format!("{}::{member}", id.qualified());
                    if f7_local {
                        unused.f7.push(qualified.clone());
                    }
                    if split_local {
                        unused.split_pub.push(qualified);
                    }
                }
            }
        }
        for name in &scope.public_modules {
            let id = ItemId {
                module: module.clone(),
                name: name.clone(),
            };
            if !consumer_exports.contains(&id) && !references.modules.contains(&id) {
                unused.split_pub.push(id.qualified());
            }
        }
    }
    unused
}

fn exported_items<'a>(
    scopes: &Scopes,
    roots: impl Iterator<Item = &'a Module>,
) -> BTreeSet<ItemId> {
    let mut items = BTreeSet::new();
    let mut visited = BTreeSet::new();
    for root in roots {
        visit_exports(scopes, root, &mut items, &mut visited);
    }
    items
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
            if !import.glob {
                output.insert(target.clone());
            }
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
    // A module re-export gives F7 reach. Only consumer exports exempt its contents
    // from the per-item baseline, which otherwise requires direct references.
    reexports: BTreeSet<ItemId>,
    visited_reexports: BTreeSet<Module>,
    members: BTreeMap<String, BTreeSet<String>>,
}

impl ExternalReferences {
    fn has_external_member(&self, package: &str, member: &str) -> bool {
        self.members
            .get(member)
            .is_some_and(|owners| owners.iter().any(|owner| owner != package))
    }

    fn record_path(
        &mut self,
        scopes: &Scopes,
        path: &[String],
        item: ItemId,
        glob: bool,
        public: bool,
    ) {
        // A re-export can lead through a module outside the definition's ancestry.
        if !path.starts_with(&item.module) {
            for len in 2..path.len() {
                let prefix = &path[..len];
                if !scopes.contains_key(prefix) {
                    break;
                }
                self.modules.insert(ItemId {
                    module: prefix[..len - 1].to_vec(),
                    name: prefix[len - 1].clone(),
                });
            }
        }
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
                visit_exports(
                    scopes,
                    &child,
                    &mut self.reexports,
                    &mut self.visited_reexports,
                );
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
            let public = index > 0 && stream[index - 1].text == "pub";
            exports(&import.tree, &mut Vec::new(), &mut |path, glob, _alias| {
                if let Some(item) = resolve(scopes, module, path)
                    && item.module.first().is_some_and(|package| package != owner)
                {
                    references.record_path(scopes, path, item, glob, public);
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
                references.record_path(scopes, &path, item, false, false);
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
