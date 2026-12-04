//! Require an operator summary for every refusal exposed by the Host facade.
use std::collections::{BTreeMap, BTreeSet};

use syn::{Attribute, Expr, Item, Lit, Meta, Type, UseTree, Visibility};

use crate::cargo_features::predicate_allowed;
use crate::config::{diagnostic, string, Code, Diagnostic, Files};
use crate::inputs::Inputs;

const HOST: &str = "workspaces/worth-query/crates/worth-query-host/src";
const TRAIT: &str = "WorthQueryUserFacingRefusal";

pub fn check(input: &Inputs) -> Vec<Diagnostic> {
    let roots = input
        .manifests
        .iter()
        .filter_map(|(manifest, document)| {
            let name = string(document.get("package")?, "name");
            let (directory, _) = manifest.rsplit_once('/')?;
            Some((name.replace('-', "_"), format!("{directory}/src")))
        })
        .collect();
    check_files(&input.files, &roots)
}

fn check_files(files: &Files, roots: &BTreeMap<String, String>) -> Vec<Diagnostic> {
    let mut exports = Exports {
        files,
        roots,
        visited: BTreeSet::new(),
        refusals: BTreeSet::new(),
    };
    let facade = format!("{HOST}/facade");
    if let Err(error) = exports.module(HOST, &facade, true) {
        return vec![diagnostic(Code::HostRefusal, &facade, error)];
    }
    let implementations = match implementations(files) {
        Ok(implemented) => implemented,
        Err(error) => return vec![diagnostic(Code::HostRefusal, HOST, error)],
    };
    exports
        .refusals
        .into_iter()
        .filter(|(public, source)| {
            !implementations.contains(public)
                && !implementations.contains(source)
                && !covered_by_rename(files, &implementations, public)
        })
        .map(|(public, _)| {
            diagnostic(
                Code::HostRefusal,
                &public,
                format!("Host facade refusal requires a {TRAIT} implementation"),
            )
        })
        .collect()
}

struct Exports<'a> {
    files: &'a Files,
    roots: &'a BTreeMap<String, String>,
    visited: BTreeSet<(String, bool)>,
    refusals: BTreeSet<(String, String)>,
}

impl Exports<'_> {
    fn module(&mut self, root: &str, module: &str, is_facade: bool) -> Result<(), String> {
        if !self.visited.insert((module.to_owned(), is_facade)) {
            return Ok(());
        }
        let flat = format!("{module}.rs");
        let nested = format!("{module}/mod.rs");
        if let Some((path, source)) = self
            .files
            .get_key_value(&flat)
            .or_else(|| self.files.get_key_value(&nested))
        {
            let syntax = syn::parse_file(source).map_err(|error| format!("{path}: {error}"))?;
            return self.items(root, module, is_facade, &syntax.items);
        }
        if let Some((parent, name)) = module.rsplit_once('/')
            && let Some(source) = self
                .files
                .get(&format!("{parent}.rs"))
                .or_else(|| self.files.get(&format!("{parent}/mod.rs")))
        {
            let syntax = syn::parse_file(source).map_err(|error| format!("{parent}: {error}"))?;
            for item in syntax.items {
                if let Item::Mod(child) = item
                    && child.ident == name
                    && let Some((_, contents)) = child.content
                {
                    return self.items(root, module, is_facade, &contents);
                }
            }
        }
        Err(format!("missing facade export module: {module}"))
    }

    fn items(
        &mut self,
        root: &str,
        module: &str,
        is_facade: bool,
        items: &[Item],
    ) -> Result<(), String> {
        for item in items {
            match item {
                Item::Use(import) if public(&import.vis) => {
                    let base = module
                        .rsplit_once('/')
                        .map(|(parent, _)| parent)
                        .unwrap_or(root);
                    self.import(root, module, base, &mut Vec::new(), &import.tree)?;
                }
                Item::Mod(child) if is_facade && public(&child.vis) => {
                    let child_module = format!("{module}/{}", child.ident);
                    if let Some((_, contents)) = &child.content {
                        self.items(root, &child_module, true, contents)?;
                    } else {
                        self.module(root, &child_module, true)?;
                    }
                }
                Item::Enum(item) if public(&item.vis) => self.record(&item.ident.to_string(), None),
                Item::Struct(item) if public(&item.vis) => {
                    self.record(&item.ident.to_string(), None)
                }
                Item::Type(item) if public(&item.vis) => {
                    self.record(&item.ident.to_string(), last_type_name(&item.ty))
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn import(
        &mut self,
        root: &str,
        module: &str,
        parent: &str,
        path: &mut Vec<String>,
        tree: &UseTree,
    ) -> Result<(), String> {
        match tree {
            UseTree::Path(segment) => {
                path.push(segment.ident.to_string());
                self.import(root, module, parent, path, &segment.tree)?;
                path.pop();
            }
            UseTree::Group(group) => {
                for member in &group.items {
                    self.import(root, module, parent, path, member)?;
                }
            }
            UseTree::Name(name) => self.record(&name.ident.to_string(), None),
            UseTree::Rename(rename) => {
                self.record(&rename.rename.to_string(), Some(rename.ident.to_string()))
            }
            UseTree::Glob(_) => {
                let Some((anchor, tail)) = path.split_first() else {
                    return Err(format!("{module}: glob export lacks a module path"));
                };
                let (target_root, base) = match anchor.as_str() {
                    "crate" => (root, root.to_owned()),
                    "self" => (root, module.to_owned()),
                    "super" => (root, parent.to_owned()),
                    external => {
                        let Some(external_root) = self.roots.get(external) else {
                            return Err(format!(
                                "{module}: glob export cannot resolve crate {external}"
                            ));
                        };
                        (external_root.as_str(), external_root.clone())
                    }
                };
                let target = if tail.is_empty() {
                    format!("{base}/lib")
                } else {
                    format!("{base}/{}", tail.join("/"))
                };
                self.module(target_root, &target, false)?;
            }
        }
        Ok(())
    }

    fn record(&mut self, name: &str, source: Option<String>) {
        if ["Denial", "Refused", "Stop", "Failure"]
            .iter()
            .any(|suffix| name.ends_with(suffix))
        {
            self.refusals
                .insert((name.to_owned(), source.unwrap_or_else(|| name.to_owned())));
        }
    }
}

// Follow a public rename to the same nominal type when the facade lifts
// both that type and its alias from upstream API namespaces.
fn covered_by_rename(files: &Files, implementations: &BTreeSet<String>, public: &str) -> bool {
    let needle = format!("as {public}");
    files.iter().any(|(path, source)| {
        path.ends_with(".rs")
            && path.contains("/src/")
            && source.contains(&needle)
            && syn::parse_file(source).is_ok_and(|syntax| {
                syntax.items.into_iter().any(|item| {
                    matches!(item, Item::Use(import) if matches!(import.vis, Visibility::Public(_))
                        && renamed_implementation(&import.tree, implementations, public))
                })
            })
    })
}

fn renamed_implementation(
    tree: &UseTree,
    implementations: &BTreeSet<String>,
    public: &str,
) -> bool {
    match tree {
        UseTree::Path(path) => renamed_implementation(&path.tree, implementations, public),
        UseTree::Group(group) => group
            .items
            .iter()
            .any(|item| renamed_implementation(item, implementations, public)),
        UseTree::Rename(rename) => {
            rename.rename == public && implementations.contains(&rename.ident.to_string())
        }
        _ => false,
    }
}

fn public(visibility: &Visibility) -> bool {
    matches!(visibility, Visibility::Public(_))
}

fn last_type_name(ty: &Type) -> Option<String> {
    let Type::Path(path) = ty else { return None };
    Some(path.path.segments.last()?.ident.to_string())
}

fn implementations(files: &Files) -> Result<BTreeSet<String>, String> {
    let mut implemented = BTreeSet::new();
    for (path, source) in files {
        if !path.starts_with(&format!("{HOST}/"))
            || !path.ends_with(".rs")
            || !source.contains(TRAIT)
        {
            continue;
        }
        let syntax = syn::parse_file(source).map_err(|error| format!("{path}: {error}"))?;
        for item in syntax.items {
            if let Item::Macro(ref declaration) = item
                && included_in_full_host(path, &declaration.attrs)
            {
                let name = declaration.mac.path.get_ident().map(ToString::to_string);
                let types = match name.as_deref() {
                    Some("report_summaries") => declaration.mac.tokens.clone(),
                    Some("classified_summaries") => {
                        declaration.mac.tokens.clone().into_iter().skip(2).collect()
                    }
                    _ => continue,
                };
                use syn::parse::Parser as _;
                let types = syn::punctuated::Punctuated::<Type, syn::Token![,]>::parse_terminated
                    .parse2(types)
                    .map_err(|error| format!("{path}: {error}"))?;
                implemented.extend(types.iter().filter_map(last_type_name));
            }
            if let Item::Impl(implementation) = item
                && let Some((None, trait_path, _)) = implementation.trait_
                && trait_path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == TRAIT)
                && included_in_full_host(path, &implementation.attrs)
                && let Some(target) = last_type_name(&implementation.self_ty)
            {
                implemented.insert(target);
            }
        }
    }
    Ok(implemented)
}

// The default build includes each approved optional Host subsystem. Conditionals
// that need a non-product predicate cannot certify a shipped refusal summary.
fn included_in_full_host(path: &str, attrs: &[Attribute]) -> bool {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("cfg"))
        .all(|attr| {
            let Ok(Meta::NameValue(predicate)) = attr.parse_args::<Meta>() else {
                return false;
            };
            let Expr::Lit(literal) = predicate.value else {
                return false;
            };
            predicate.path.is_ident("feature")
                && matches!(literal.lit, Lit::Str(name) if predicate_allowed(path, &name.value()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exported_refusal_without_a_summary_fails() {
        let mut files = Files::from([
            (
                format!("{HOST}/facade.rs"),
                "pub mod branches { pub use crate::branch::*; }".into(),
            ),
            (
                format!("{HOST}/branch.rs"),
                "pub enum MergeDenial {} pub(crate) enum InternalStop {}".into(),
            ),
        ]);
        let roots = BTreeMap::new();
        let missing = check_files(&files, &roots);
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].code, Code::HostRefusal);
        assert_eq!(missing[0].subject, "MergeDenial");
        files.insert(
            format!("{HOST}/summary.rs"),
            "impl WorthQueryUserFacingRefusal for MergeDenial {}".into(),
        );
        assert!(check_files(&files, &roots).is_empty());
    }

    #[test]
    fn default_host_refusals_accept_approved_features_but_require_production_coverage() {
        let mut files = Files::from([(
            format!("{HOST}/facade.rs"),
            r#"#[cfg(feature = "schedules")] pub enum ScheduleDenial {}"#.into(),
        )]);
        let summary = format!("{HOST}/summary.rs");
        for predicate in ["test", r#"feature = "schedules""#] {
            files.insert(
                summary.clone(),
                format!(
                    "#[cfg({predicate})] impl WorthQueryUserFacingRefusal for ScheduleDenial {{}}"
                ),
            );
            assert_eq!(
                check_files(&files, &BTreeMap::new()).is_empty(),
                predicate != "test"
            );
        }
    }
}
