//! Rust declarations and imports used by the execution contract and visibility checks.
use std::collections::{BTreeMap, BTreeSet};

use syn::{ImplItem, Item, Type};

use super::{
    mechanisms::{exports, is_public},
    ExecutionSource,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Trait,
    Type,
    Value,
}

#[derive(Debug)]
pub(super) struct Declaration {
    pub kind: Kind,
    pub public: bool,
    pub members: BTreeSet<String>,
    pub fields: BTreeMap<String, Vec<String>>,
}

#[derive(Debug)]
pub(super) struct Import {
    pub path: Vec<String>,
    pub glob: bool,
    pub public: bool,
    pub alias: Option<String>,
}

#[derive(Default)]
pub(super) struct Scope {
    pub items: BTreeMap<String, Declaration>,
    pub imports: Vec<Import>,
    pub public_modules: BTreeSet<String>,
}

pub(super) type Module = Vec<String>;
pub(super) type Scopes = BTreeMap<Module, Scope>;

pub(super) fn module(source: &ExecutionSource<'_>) -> Module {
    let relative = source
        .relative
        .strip_prefix("src/")
        .unwrap_or(source.relative);
    let mut parts = vec![source.package.replace('-', "_")];
    if relative != "lib.rs" {
        parts.extend(
            relative
                .trim_end_matches(".rs")
                .split('/')
                .filter(|part| *part != "mod")
                .map(str::to_owned),
        );
    }
    parts
}

pub(super) fn declaration(item: &Item) -> Option<(String, Kind, bool)> {
    let (name, kind, vis) = match item {
        Item::Trait(item) => (&item.ident, Kind::Trait, &item.vis),
        Item::TraitAlias(item) => (&item.ident, Kind::Trait, &item.vis),
        Item::Struct(item) => (&item.ident, Kind::Type, &item.vis),
        Item::Enum(item) => (&item.ident, Kind::Type, &item.vis),
        Item::Union(item) => (&item.ident, Kind::Type, &item.vis),
        Item::Type(item) => (&item.ident, Kind::Type, &item.vis),
        Item::Const(item) => (&item.ident, Kind::Value, &item.vis),
        Item::Static(item) => (&item.ident, Kind::Value, &item.vis),
        Item::Fn(item) => (&item.sig.ident, Kind::Value, &item.vis),
        _ => return None,
    };
    Some((name.to_string(), kind, is_public(vis)))
}

pub(super) fn type_path(ty: &Type) -> Option<&syn::Path> {
    match ty {
        Type::Path(path) if path.qself.is_none() => Some(&path.path),
        Type::Reference(reference) => type_path(&reference.elem),
        Type::Paren(parens) => type_path(&parens.elem),
        _ => None,
    }
}

pub(super) fn path_names(path: &syn::Path) -> Vec<String> {
    path.segments.iter().map(|s| s.ident.to_string()).collect()
}

pub(super) fn item_scopes(
    items: &[Item],
    module: &Module,
    scopes: &mut Scopes,
    impl_members: &mut Vec<(Module, Vec<String>, Vec<String>)>,
) {
    let mut scope = Scope::default();
    for item in items {
        if let Some((name, kind, public)) = declaration(item) {
            let fields = match item {
                Item::Struct(item) => item
                    .fields
                    .iter()
                    .enumerate()
                    .filter_map(|(index, field)| {
                        let name = field
                            .ident
                            .as_ref()
                            .map_or_else(|| index.to_string(), ToString::to_string);
                        Some((name, path_names(type_path(&field.ty)?)))
                    })
                    .collect(),
                _ => BTreeMap::new(),
            };
            scope.items.insert(
                name,
                Declaration {
                    kind,
                    public,
                    members: BTreeSet::new(),
                    fields,
                },
            );
        }
        match item {
            Item::Use(import) => {
                exports(&import.tree, &mut Vec::new(), &mut |path, glob, alias| {
                    scope.imports.push(Import {
                        path: path.to_vec(),
                        glob,
                        public: is_public(&import.vis),
                        alias,
                    });
                });
            }
            Item::Mod(child) => {
                let name = child.ident.to_string();
                if is_public(&child.vis) {
                    scope.public_modules.insert(name.clone());
                }
                if let Some((_, items)) = &child.content {
                    let mut child_module = module.clone();
                    child_module.push(name);
                    item_scopes(items, &child_module, scopes, impl_members);
                }
            }
            Item::Impl(implementation) if implementation.trait_.is_none() => {
                let Some(ty) = type_path(&implementation.self_ty) else {
                    continue;
                };
                let members = implementation
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        ImplItem::Fn(method) if is_public(&method.vis) => {
                            Some(method.sig.ident.to_string())
                        }
                        ImplItem::Const(value) if is_public(&value.vis) => {
                            Some(value.ident.to_string())
                        }
                        ImplItem::Type(ty) if is_public(&ty.vis) => Some(ty.ident.to_string()),
                        _ => None,
                    })
                    .collect();
                impl_members.push((module.clone(), path_names(ty), members));
            }
            _ => {}
        }
    }
    scopes.insert(module.clone(), scope);
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ItemId {
    pub module: Module,
    pub name: String,
}

impl ItemId {
    pub(super) fn qualified(&self) -> String {
        format!("{}::{}", self.module.join("::"), self.name)
    }
}

/// Follow explicit module paths, imports and re-exports. For unqualified paths
/// a local definition shadows imported globs.
pub(super) fn resolve(scopes: &Scopes, module: &Module, path: &[String]) -> Option<ItemId> {
    resolve_inner(scopes, module, path, &mut BTreeSet::new())
}

fn resolve_inner(
    scopes: &Scopes,
    module: &Module,
    path: &[String],
    active: &mut BTreeSet<(Module, Vec<String>)>,
) -> Option<ItemId> {
    let key = (module.clone(), path.to_vec());
    if !active.insert(key.clone()) {
        return None;
    }
    resolve_path(scopes, module, path, active)
}

fn resolve_path(
    scopes: &Scopes,
    current: &Module,
    path: &[String],
    active: &mut BTreeSet<(Module, Vec<String>)>,
) -> Option<ItemId> {
    let (base, path) = anchored(scopes, current, path)?;
    if path.is_empty() {
        let (name, parent) = base.split_last()?;
        return Some(ItemId {
            module: parent.to_vec(),
            name: name.clone(),
        });
    }
    resolve_in(scopes, &base, path, active)
}

fn resolve_in(
    scopes: &Scopes,
    module: &Module,
    path: &[String],
    active: &mut BTreeSet<(Module, Vec<String>)>,
) -> Option<ItemId> {
    let (name, rest) = path.split_first()?;
    let mut child = module.clone();
    child.push(name.clone());
    if scopes.contains_key(&child) {
        return if rest.is_empty() {
            Some(ItemId {
                module: module.clone(),
                name: name.clone(),
            })
        } else {
            resolve_in(scopes, &child, rest, active)
        };
    }
    let scope = scopes.get(module)?;
    if scope.items.contains_key(name) {
        return Some(ItemId {
            module: module.clone(),
            name: name.clone(),
        });
    }
    for import in &scope.imports {
        let last = import.alias.as_ref().or_else(|| import.path.last());
        if !import.glob && last != Some(name) {
            continue;
        }
        let Some(target) = resolve_inner(scopes, module, &import.path, active) else {
            continue;
        };
        let mut target_module = target.module.clone();
        target_module.push(target.name.clone());
        if import.glob || scopes.contains_key(&target_module) && !rest.is_empty() {
            if let Some(found) = resolve_inner(
                scopes,
                &target_module,
                if import.glob { path } else { rest },
                active,
            ) {
                return Some(found);
            }
        } else if !import.glob {
            return Some(target);
        }
    }
    None
}

fn anchored<'a>(
    scopes: &Scopes,
    current: &Module,
    path: &'a [String],
) -> Option<(Module, &'a [String])> {
    let (head, tail) = path.split_first()?;
    let root = vec![head.clone()];
    if head == "crate" {
        return Some((current[..1].to_vec(), tail));
    }
    if scopes.contains_key(&root) {
        return Some((root, tail));
    }
    let mut base = current.clone();
    let mut remaining = path;
    while let Some((prefix, rest)) = remaining.split_first() {
        match prefix.as_str() {
            "self" => {}
            "super" if base.len() > 1 => {
                base.pop();
            }
            "super" => return None,
            _ => break,
        }
        remaining = rest;
    }
    Some((base, remaining))
}

pub(super) fn provided_item<'a>(scopes: &'a Scopes, id: &ItemId) -> Option<&'a Declaration> {
    scopes.get(&id.module)?.items.get(&id.name)
}
