//! Crate-aware checks over execution declarations and their Rust item syntax.
use syn::{Expr, FnArg, ImplItem, Item, Pat, Signature, Type};

use super::{
    contracts::{ContractChecks, Registry},
    item_index::{
        item_scopes, module, path_names, provided_item, resolve, type_path, ItemId, Module, Scopes,
    },
    mechanisms::{compatibility_name, exports, forwarded_call, is_facade, is_public},
    public_reach, ExecutionSource, Findings, Rule,
};
use crate::config::Files;

pub(super) fn inspect_sources(
    sources: &[ExecutionSource<'_>],
    consumer_sources: &[ExecutionSource<'_>],
    files: &Files,
    roots: &[(&str, &str)],
    facade: &str,
    registry: &Registry,
    findings: &mut Findings,
) -> Result<(), String> {
    let parsed = sources
        .iter()
        .filter(|source| source.relative.starts_with("src/"))
        .map(|source| {
            syn::parse_file(source.text)
                .map(|file| (source, module(source), file))
                .map_err(|error| format!("{}: {error}", source.path))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut scopes = Scopes::new();
    let mut impl_members = Vec::new();
    for (_, module, file) in &parsed {
        item_scopes(&file.items, module, &mut scopes, &mut impl_members);
    }
    for (module, path, members) in impl_members {
        if let Some(target) = resolve(&scopes, &module, &path)
            && let Some(decl) = scopes
                .get_mut(&target.module)
                .and_then(|scope| scope.items.get_mut(&target.name))
        {
            decl.members.extend(members);
        }
    }

    let mut contracts = ContractChecks::new(&scopes, registry);
    let mut contract_problems = Vec::new();
    for (source, module, file) in parsed {
        contracts.inspect(&file.items, &module, &mut contract_problems);
        let rule = ItemRules {
            source,
            scopes: &scopes,
            facade,
        };
        rule.inspect(&file.items, &module, findings);
    }
    findings.extend(Rule::Traits, contract_problems);
    contracts.verify()?;
    let mut consumer_roots = Vec::new();
    for source in consumer_sources
        .iter()
        .filter(|source| source.relative.starts_with("src/"))
    {
        let file =
            syn::parse_file(source.text).map_err(|error| format!("{}: {error}", source.path))?;
        let module = module(source);
        item_scopes(&file.items, &module, &mut scopes, &mut Vec::new());
        if source.relative == "src/lib.rs" {
            consumer_roots.push(module);
        }
    }
    let unreachable = public_reach::unneeded(&scopes, sources, files, roots, &consumer_roots);
    findings.extend(Rule::Unreachable, unreachable.f7);
    findings.split_pub = unreachable.split_pub;
    Ok(())
}

struct ItemRules<'a> {
    source: &'a ExecutionSource<'a>,
    scopes: &'a Scopes,
    facade: &'a str,
}

impl ItemRules<'_> {
    fn inspect(&self, items: &[Item], module: &Module, findings: &mut Findings) {
        for item in items {
            match item {
                Item::Mod(item) => {
                    let name = item.ident.to_string();
                    if name == "runtime_forwarding" {
                        findings.add(
                            Rule::Forwarding,
                            format!("{} declares {name}", self.source.path),
                        );
                    }
                    self.compatibility(&item.attrs, &name, findings);
                    if let Some((_, children)) = &item.content {
                        let mut child = module.clone();
                        child.push(name);
                        self.inspect(children, &child, findings);
                    }
                }
                Item::Fn(item) => {
                    self.compatibility(&item.attrs, &item.sig.ident.to_string(), findings);
                    self.forwarding(module, None, &item.sig, &item.block, findings);
                }
                Item::Impl(item) => {
                    for child in &item.items {
                        if let ImplItem::Fn(method) = child {
                            self.compatibility(
                                &method.attrs,
                                &method.sig.ident.to_string(),
                                findings,
                            );
                            self.forwarding(
                                module,
                                Some(&item.self_ty),
                                &method.sig,
                                &method.block,
                                findings,
                            );
                        }
                    }
                }
                Item::Use(item) if is_public(&item.vis) => {
                    exports(&item.tree, &mut Vec::new(), &mut |path, _, alias| {
                        let root = path.first();
                        let explicitly_foreign = root.is_some_and(|root| {
                            root != &module[0] && self.scopes.contains_key(&vec![root.clone()])
                        });
                        let resolves_foreign = !explicitly_foreign
                            && resolve(self.scopes, module, path).is_some_and(|item| {
                                item.module.first().is_some_and(|owner| owner != &module[0])
                            });
                        if !is_facade(self.source, self.facade)
                            && (explicitly_foreign || resolves_foreign)
                        {
                            findings.add(
                                Rule::Reexports,
                                format!("{} exports {}", self.source.path, path.join("::")),
                            );
                        }
                        if let Some(name) = alias.as_ref().or(path.last()) {
                            self.compatibility(&item.attrs, name, findings);
                        }
                    });
                }
                Item::Type(item) if is_public(&item.vis) => {
                    self.compatibility(&item.attrs, &item.ident.to_string(), findings);
                }
                _ => {}
            }
        }
    }

    fn compatibility(&self, attrs: &[syn::Attribute], name: &str, findings: &mut Findings) {
        let deprecated = attrs.iter().any(|attr| attr.path().is_ident("deprecated"));
        if deprecated || compatibility_name(name) {
            findings.add(
                Rule::Compatibility,
                format!("{} declares {name}", self.source.path),
            );
        }
    }

    fn forwarding(
        &self,
        module: &Module,
        self_type: Option<&Type>,
        sig: &Signature,
        body: &syn::Block,
        findings: &mut Findings,
    ) {
        let name = sig.ident.to_string();
        let Some(receiver) = forwarded_call(body, &name) else {
            return;
        };
        let receiver = self.receiver_type(module, self_type, sig, receiver);
        if receiver.is_some_and(|item| item.module.first().is_some_and(|owner| owner != &module[0]))
        {
            findings.add(
                Rule::Forwarding,
                format!("{} forwards {name}", self.source.path),
            );
        }
    }

    fn receiver_type(
        &self,
        module: &Module,
        self_type: Option<&Type>,
        sig: &Signature,
        receiver: &Expr,
    ) -> Option<ItemId> {
        match receiver {
            Expr::Path(path) => {
                let mut names = path_names(&path.path);
                if names.len() == 1 {
                    let ty = if names[0] == "self" {
                        self_type?
                    } else {
                        sig.inputs.iter().find_map(|argument| {
                            let FnArg::Typed(argument) = argument else { return None };
                            matches!(&*argument.pat, Pat::Ident(pattern) if pattern.ident == names[0])
                                .then_some(&*argument.ty)
                        })?
                    };
                    names = path_names(type_path(ty)?);
                } else {
                    names.pop();
                }
                resolve(self.scopes, module, &names)
            }
            Expr::Field(field) => {
                let base = self.receiver_type(module, self_type, sig, &field.base)?;
                let name = match &field.member {
                    syn::Member::Named(name) => name.to_string(),
                    syn::Member::Unnamed(index) => index.index.to_string(),
                };
                resolve(
                    self.scopes,
                    &base.module,
                    provided_item(self.scopes, &base)?.fields.get(&name)?,
                )
            }
            Expr::Reference(reference) => {
                self.receiver_type(module, self_type, sig, &reference.expr)
            }
            Expr::Paren(parens) => self.receiver_type(module, self_type, sig, &parens.expr),
            _ => None,
        }
    }
}
