//! `#[derive(WorthNamingScheme)]`: what a persistent naming scheme names,
//! its roles, the discriminator that splits each role, its group
//! continuity rules and its split and merge postures.

use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Path, Result};

use crate::attr::{Attrs, Value};
use crate::fields::{named_fields, persisted};

const KEYS: &str =
    "scheme, version, entity, relation, group, role, split(..), continuity(..), on_split, on_merge";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !named_fields(&input, "naming scheme")?.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "a naming scheme is a unit struct; its names belong to the rows it names",
        ));
    }
    let name = attrs.name("scheme", "acme.parts")?;
    let version = attrs.version()?;
    let (target, kind, group) = target(&mut attrs)?;
    let role =
        match attrs.take("role")? {
            Some(entry) => entry.path()?.clone(),
            None => return Err(Error::new(
                attrs.span(),
                "a scheme names its roles: add `role = RoleEnum` (a #[derive(WorthNameRole)] enum)",
            )),
        };
    let mut decl = quote! {
        ::worth_query_decl::NamingSchemeDecl::new::<#role>(#name, #version, ::worth_query_decl::NamedKind::#kind)
    };
    let mut checks = Vec::new();
    if let Some(entry) = attrs.take("split")? {
        let Value::List(rules) = &entry.value else {
            return Err(Error::new(
                entry.span(),
                "write `split(Role = Discriminator, ...)`",
            ));
        };
        if rules.is_empty() {
            return Err(Error::new(
                entry.span(),
                "`split()` names no rule; write `split(Role = Discriminator, ...)` or remove it",
            ));
        }
        let mut seen = BTreeSet::new();
        let mut splits = Vec::new();
        for rule in rules {
            let variant = rule.path.get_ident().ok_or_else(|| {
                Error::new(
                    rule.span(),
                    "a split rule starts with one role variant: `Edge = Ordinal`",
                )
            })?;
            if !seen.insert(persisted(variant)) {
                return Err(Error::new(
                    rule.span(),
                    format!("duplicate split discriminator for role `{variant}`; siblings of one role are told apart one way"),
                ));
            }
            let discriminator = rule.path()?;
            splits.push(quote! {
                ::worth_query_decl::SplitRule::new(
                    <#role>::#variant as u16,
                    <#discriminator as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT,
                )
            });
            checks.push(quote!(splits::<#discriminator>();));
        }
        decl.extend(quote!(.splits(&[#(#splits),*])));
    }
    match (attrs.take("continuity")?, group) {
        (Some(entry), true) => {
            let mut seen = BTreeSet::new();
            let mut rules = Vec::new();
            let listed = entry.names()?;
            if listed.is_empty() {
                return Err(Error::new(
                    entry.span(),
                    "`continuity()` names no rule; list at least one of `anchor`, `boundary`, `producer_role`",
                ));
            }
            for rule in listed {
                let word = rule.get_ident().map(ToString::to_string).unwrap_or_default();
                let rule_ident = match word.as_str() {
                    "anchor" => quote!(Anchor),
                    "boundary" => quote!(Boundary),
                    "producer_role" => quote!(ProducerRole),
                    _ => return Err(Error::new_spanned(rule, "a continuity rule is `anchor`, `boundary` or `producer_role`")),
                };
                if !seen.insert(word) {
                    return Err(Error::new_spanned(rule, "this continuity rule is listed twice"));
                }
                rules.push(quote!(::worth_query_decl::ContinuityRule::#rule_ident));
            }
            decl.extend(quote!(.continuity(&[#(#rules),*])));
        }
        (Some(entry), false) => {
            return Err(Error::new(
                entry.span(),
                "continuity rules decide which group keeps its name; an entity or relation name continues with its row, so remove `continuity`",
            ))
        }
        (None, true) => {
            return Err(Error::new(
                attrs.span(),
                "a group has no row of its own: add `continuity(anchor, boundary, producer_role)` (any order, at least one) so its name has a successor",
            ))
        }
        (None, false) => {}
    }
    for (key, method) in [
        ("on_split", quote!(on_split)),
        ("on_merge", quote!(on_merge)),
    ] {
        if let Some(entry) = attrs.take(key)? {
            let posture = match entry.word()?.as_str() {
                "keep_parent" => quote!(KeepParent),
                "mint_new" => quote!(MintNew),
                _ => {
                    return Err(Error::new(
                        entry.span(),
                        format!("{key} is `keep_parent` or `mint_new`"),
                    ))
                }
            };
            decl.extend(quote!(.#method(::worth_query_decl::LineagePosture::#posture)));
        }
    }
    attrs.finish(KEYS)?;
    let ident = &input.ident;
    let checks = (!checks.is_empty()).then(|| {
        quote! {
            const _: fn() = || {
                fn splits<D: ::worth_query_decl::WorthNameDiscriminator<Role = #role>>() {}
                #(#checks)*
            };
        }
    });
    Ok(quote! {
        impl ::worth_query_decl::WorthNamingScheme for #ident {
            type Target = #target;
            type Role = #role;
            const SCHEME: ::worth_query_decl::NamingSchemeDecl = #decl;
        }
        #checks
    })
}

/// The named rows: `entity = E`, `relation = R` or `group = R`, and
/// whether the scheme names groups.
fn target(attrs: &mut Attrs) -> Result<(Path, TokenStream, bool)> {
    let mut found = Vec::new();
    for key in ["entity", "relation", "group"] {
        if let Some(entry) = attrs.take(key)? {
            found.push((key, entry.path()?.clone(), entry.span()));
        }
    }
    let (key, path, _) = match found.as_slice() {
        [one] => one.clone(),
        [] => {
            return Err(Error::new(
                attrs.span(),
                "name what the scheme names: `entity = E`, `relation = R` (its edges) or `group = R` (the groups R connects)",
            ))
        }
        [_, (_, _, span), ..] => {
            return Err(Error::new(*span, "a scheme names one kind: `entity`, `relation` or `group`"))
        }
    };
    let (kind, group) = match key {
        "entity" => (
            quote!(Entity(<#path as ::worth_query_decl::WorthEntity>::ENTITY.name())),
            false,
        ),
        "relation" => (
            quote!(Relation(<#path as ::worth_query_decl::WorthRelation>::RELATION.name())),
            false,
        ),
        _ => (
            quote!(Group { relation: <#path as ::worth_query_decl::WorthRelation>::RELATION.name() }),
            true,
        ),
    };
    Ok((path, kind, group))
}
