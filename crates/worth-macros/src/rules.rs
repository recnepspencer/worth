//! Declarative rules, invariants, gates, and branch policies:
//! - `#[derive(WorthBoundRule)]`
//! - `#[derive(WorthPolicy)]`
//! - `#[worth_query_decl::rule(...)]`
//! - `#[worth_query_decl::invariant(...)]`
//! - `#[worth_query_decl::gate(...)]`

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{DeriveInput, Error, Ident, ItemFn, Result};

use crate::attr::{Attrs, Entry, Value};
use crate::fields::named_fields;

pub(crate) fn snake_to_pascal(ident: &Ident) -> Ident {
    let raw = ident.to_string();
    let trimmed = raw.strip_prefix("r#").unwrap_or(&raw);
    let mut out = String::with_capacity(trimmed.len());
    for part in trimmed.split('_').filter(|s| !s.is_empty()) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        out.push_str("Rule");
    }
    format_ident!("{out}", span = ident.span())
}

pub(crate) fn parse_attr_args(
    attr: proc_macro::TokenStream,
    span: proc_macro2::Span,
) -> Result<Attrs> {
    let tokens: TokenStream = attr.into();
    let attr_item: syn::Attribute = syn::parse_quote!(#[worth(#tokens)]);
    Attrs::parse(&[attr_item], span)
}

fn parse_watches(entry: &Entry) -> Result<Vec<TokenStream>> {
    let items = entry.list("watch(Entity, links(Relation), ...)")?;
    let mut out = Vec::new();
    for item in items {
        if matches!(&item.value, Value::Flag) {
            let entity = &item.path;
            out.push(quote!(::worth_query_decl::lowering::Watch::rows::<#entity>()));
        } else if matches!(&item.value, Value::List(_)) && item.key() == "links" {
            for rel in item.names()? {
                out.push(quote!(::worth_query_decl::lowering::Watch::links::<#rel>()));
            }
        } else {
            return Err(Error::new(
                item.span(),
                "write entity names or `links(Relation, ...)` inside `watch(...)`",
            ));
        }
    }
    Ok(out)
}

/// `#[derive(WorthBoundRule)] #[worth(name = "...", watch(...), reads(...))]`
pub(crate) fn derive_bound_rule(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    if !named_fields(&input, "bound rule")?.is_empty() {
        return Err(Error::new(ident.span(), "a bound rule is a unit struct"));
    }
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let name = attrs.name("acme.bound_rule")?;
    let watched = attrs
        .take("watch")?
        .ok_or_else(|| Error::new(attrs.span(), "a bound rule declares `watch(Entity, ...)`"))?;
    let watches = parse_watches(&watched)?;
    let reads = attrs.optional_names("reads")?;
    attrs.finish("name, watch(..), reads(..)")?;
    Ok(quote! {
        impl ::worth_query_decl::lowering::WorthBoundChangeRule for #ident {
            const NAME: &'static str = #name;
            const WATCH: &'static [::worth_query_decl::lowering::Watch] = &[#(#watches),*];
            const READS: &'static [::worth_query_decl::lowering::EntityDecl] = &[
                #(<#reads as ::worth_query_decl::lowering::WorthEntity>::ENTITY),*
            ];
        }
        impl ::worth_query_decl::lowering::WorthRule for #ident {
            const RULE: ::worth_query_decl::lowering::RuleDecl =
                ::worth_query_decl::lowering::RuleDecl::bound_changes::<Self>();
        }
    })
}

/// `#[derive(WorthPolicy)] #[worth(name = "...", gates(...), approvals(...))]`
pub(crate) fn derive_policy(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    if !named_fields(&input, "policy")?.is_empty() {
        return Err(Error::new(ident.span(), "a branch policy is a unit struct"));
    }
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let name = attrs.name("acme.policy")?;
    let gates = attrs.optional_names("gates")?;
    let approvals = attrs.optional_names("approvals")?;
    attrs.finish("name, gates(..), approvals(..)")?;
    Ok(quote! {
        impl ::worth_query_decl::lowering::WorthBranchPolicy for #ident {
            const POLICY: ::worth_query_decl::lowering::BranchPolicyDecl =
                ::worth_query_decl::lowering::BranchPolicyDecl::new(
                    #name,
                    &[#(<#gates as ::worth_query_decl::lowering::PolicyGate>::GATE),*],
                    &[#(#approvals),*],
                );
        }
    })
}

fn struct_ident(attrs: &mut Attrs, fn_ident: &Ident) -> Result<Ident> {
    match attrs.take("as")? {
        Some(entry) => entry
            .path()?
            .get_ident()
            .cloned()
            .ok_or_else(|| Error::new(entry.span(), "write `as = TypeName`")),
        None => Ok(snake_to_pascal(fn_ident)),
    }
}

/// `#[worth_query_decl::rule(name = "...", watch(...), reads(...))]`
pub(crate) fn attr_rule(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let func: ItemFn = syn::parse(item)?;
    let fn_ident = &func.sig.ident;
    let vis = &func.vis;
    let mut attrs = parse_attr_args(attr, fn_ident.span())?;
    let name = attrs.name("acme.rule")?;
    let watched = attrs
        .take("watch")?
        .ok_or_else(|| Error::new(attrs.span(), "a rule declares `watch(Entity, ...)`"))?;
    let watches = parse_watches(&watched)?;
    let reads = attrs.optional_names("reads")?;
    let ty = struct_ident(&mut attrs, fn_ident)?;
    attrs.finish("name, watch(..), reads(..), as")?;
    Ok(quote! {
        #func
        #vis struct #ty;
        impl ::worth_query_decl::lowering::WorthRule for #ty {
            const RULE: ::worth_query_decl::lowering::RuleDecl =
                ::worth_query_decl::lowering::RuleDecl::changes(
                    #name,
                    &[#(#watches),*],
                    &[#(<#reads as ::worth_query_decl::lowering::WorthEntity>::ENTITY),*],
                    #fn_ident,
                );
        }
        impl ::worth_query_decl::__macro::WorthDeclaration for #ty {
            type Kind = ::worth_query_decl::lowering::Rule;
            type Binding = ::worth_query_decl::__macro::ManualBound;
            const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                ::worth_query_decl::__macro::ProgramEntry::Rule(
                    ::worth_query_decl::lowering::RuleDecl::of::<Self>()
                );
        }
    })
}

pub(crate) fn scope_expr(entry: &Entry, for_gate: bool) -> Result<TokenStream> {
    let word = entry.word()?;
    match (word.as_str(), for_gate) {
        ("table", _) => Ok(quote!(::worth_query_decl::Scope::table())),
        ("changed", _) => Ok(quote!(::worth_query_decl::Scope::changed())),
        ("own_row", false) => Ok(quote!(::worth_query_decl::Scope::row(changed.entity()))),
        ("children_of_parent", false) => Ok(quote!(::worth_query_decl::Scope::children_of(
            changed.parent()
        ))),
        _ => {
            let path = entry.path()?;
            if for_gate {
                Ok(quote!(#path(landing)))
            } else {
                Ok(quote!(#path(changed)))
            }
        }
    }
}

fn parse_follow_hop(entry: &Entry, first: bool) -> Result<TokenStream> {
    if matches!(&entry.value, Value::Flag) {
        let rel = &entry.path;
        return Ok(if first {
            quote!(::worth_query_decl::FollowPath::targets::<#rel>())
        } else {
            quote!(.then_targets::<#rel>())
        });
    }
    if matches!(&entry.value, Value::List(_)) && entry.key() == "targets" {
        let rels = entry.names()?;
        let [rel] = rels.as_slice() else {
            return Err(Error::new(entry.span(), "write `targets(Relation)`"));
        };
        return Ok(if first {
            quote!(::worth_query_decl::FollowPath::targets::<#rel>())
        } else {
            quote!(.then_targets::<#rel>())
        });
    }
    if matches!(&entry.value, Value::List(_)) && entry.key() == "sources" {
        let rels = entry.names()?;
        let [rel] = rels.as_slice() else {
            return Err(Error::new(entry.span(), "write `sources(Relation)`"));
        };
        return Ok(if first {
            quote!(::worth_query_decl::FollowPath::sources::<#rel>())
        } else {
            quote!(.then_sources::<#rel>())
        });
    }
    Err(Error::new(
        entry.span(),
        "write `Relation`, `targets(Relation)`, or `sources(Relation)`",
    ))
}

pub(crate) fn parse_follows(entry: Option<Entry>) -> Result<TokenStream> {
    let Some(entry) = entry else {
        return Ok(quote!(&[]));
    };
    let items =
        entry.list("follows(Relation, sources(Rel), path(Rel1, sources(Rel2)), path = CONST)")?;
    let mut exprs = Vec::with_capacity(items.len());
    for item in items {
        if let Value::Path(path) = &item.value
            && item.key() == "path"
        {
            exprs.push(quote!(#path.follow()));
        } else if let Value::List(hops) = &item.value
            && (item.key() == "path" || item.key() == "chain")
        {
            if hops.is_empty() {
                return Err(Error::new(
                    item.span(),
                    "write one or more hops inside `path(...)`",
                ));
            }
            let mut chain = TokenStream::new();
            for (i, hop) in hops.iter().enumerate() {
                chain.extend(parse_follow_hop(hop, i == 0)?);
            }
            exprs.push(quote!(#chain.follow()));
        } else {
            let single = parse_follow_hop(item, true)?;
            exprs.push(quote!(#single.follow()));
        }
    }
    Ok(quote!(&[#(#exprs),*]))
}

/// `#[worth_query_decl::invariant(name = "...", on = Entity, scope = table | changed | ...)]`
pub(crate) fn attr_invariant(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let func: ItemFn = syn::parse(item)?;
    let fn_ident = &func.sig.ident;
    let vis = &func.vis;
    let mut attrs = parse_attr_args(attr, fn_ident.span())?;
    let name = attrs.name("acme.invariant")?;
    let on = attrs.required("on", "an invariant")?.path()?.clone();
    let scope = match attrs.take("scope")? {
        Some(entry) => scope_expr(&entry, false)?,
        None => quote!(::worth_query_decl::Scope::table()),
    };
    let follows = parse_follows(attrs.take("follows")?)?;
    let ty = struct_ident(&mut attrs, fn_ident)?;
    attrs.finish("name, on, scope, follows(..), as")?;
    let call = match func.sig.inputs.len() {
        1 => quote!(#fn_ident(rows)),
        2 => quote!(#fn_ident(scope, rows)),
        _ => {
            return Err(Error::new(
                func.sig.ident.span(),
                "an invariant fn takes `(rows: ScopeRows<'_, E>)` or `(scope: &Scope<E>, rows: ScopeRows<'_, E>)`",
            ))
        }
    };
    Ok(quote! {
        #func
        #vis struct #ty;
        impl ::worth_query_decl::lowering::WorthInvariant for #ty {
            const NAME: &'static str = #name;
            type Entity = #on;
            const FOLLOWS: &'static [::worth_query_decl::lowering::Follow<Self::Entity>] = #follows;
            fn prepare_scope(changed: ::worth_query_decl::lowering::ChangedKey<'_, Self::Entity>) -> ::worth_query_decl::Scope<Self::Entity> {
                let _ = changed;
                #scope
            }
            fn check(
                scope: &::worth_query_decl::Scope<Self::Entity>,
                rows: ::worth_query_decl::ScopeRows<'_, Self::Entity>,
            ) -> ::core::result::Result<(), ::worth_query_decl::Violation> {
                let _ = scope;
                #call
            }
        }
        impl ::worth_query_decl::__macro::WorthDeclaration for #ty {
            type Kind = ::worth_query_decl::lowering::Rule;
            type Binding = ::worth_query_decl::__macro::ManualBound;
            const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                ::worth_query_decl::__macro::ProgramEntry::Rule(
                    ::worth_query_decl::lowering::RuleDecl::of::<Self>()
                );
        }
    })
}

/// `#[worth_query_decl::gate(name = "...", on = Entity, scope = changed, reasons("..."))]`
pub(crate) fn attr_gate(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let func: ItemFn = syn::parse(item)?;
    let fn_ident = &func.sig.ident;
    let vis = &func.vis;
    let mut attrs = parse_attr_args(attr, fn_ident.span())?;
    let name = attrs.name("acme.gate")?;
    let on = attrs.required("on", "a gate")?.path()?.clone();
    let scope = match attrs.take("scope")? {
        Some(entry) => scope_expr(&entry, true)?,
        None => quote!(::worth_query_decl::Scope::changed()),
    };
    let reasons = parse_string_list(attrs.take("reasons")?)?;
    let follows = parse_follows(attrs.take("follows")?)?;
    let ty = struct_ident(&mut attrs, fn_ident)?;
    attrs.finish("name, on, scope, reasons(..), follows(..), as")?;
    let call = match func.sig.inputs.len() {
        2 => quote!(#fn_ident(landing, rows)),
        3 => quote!(#fn_ident(landing, scope, rows)),
        _ => {
            return Err(Error::new(
                func.sig.ident.span(),
                "a gate fn takes `(landing: &Landing, rows: ScopeRows<'_, E>)` or `(landing: &Landing, scope: &Scope<E>, rows: ScopeRows<'_, E>)`",
            ))
        }
    };
    Ok(quote! {
        #func
        #vis struct #ty;
        impl ::worth_query_decl::lowering::WorthGate for #ty {
            const NAME: &'static str = #name;
            const REASONS: &'static [&'static str] = &[#(#reasons),*];
            type Entity = #on;
            const FOLLOWS: &'static [::worth_query_decl::lowering::Follow<Self::Entity>] = #follows;
            fn prepare_scope(landing: &::worth_query_decl::Landing) -> ::worth_query_decl::Scope<Self::Entity> {
                let _ = landing;
                #scope
            }
            fn check(
                landing: &::worth_query_decl::Landing,
                scope: &::worth_query_decl::Scope<Self::Entity>,
                rows: ::worth_query_decl::ScopeRows<'_, Self::Entity>,
            ) -> ::core::result::Result<(), ::worth_query_decl::Violation> {
                let _ = scope;
                #call
            }
        }
        impl ::worth_query_decl::lowering::PolicyGate for #ty {
            const GATE: ::worth_query_decl::lowering::BranchGateDecl =
                ::worth_query_decl::lowering::BranchGateDecl::of::<Self>();
        }
    })
}

fn parse_string_list(entry: Option<Entry>) -> Result<Vec<String>> {
    let Some(entry) = entry else {
        return Ok(Vec::new());
    };
    let Value::List(items) = &entry.value else {
        return Err(Error::new(
            entry.span(),
            "write `reasons(\"reason_a\", \"reason_b\")`",
        ));
    };
    items
        .iter()
        .map(|item| {
            if let Value::Str(s) = &item.value {
                Ok(s.value())
            } else {
                Err(Error::new(
                    item.span(),
                    "write string literals inside `reasons(\"a\", \"b\")`",
                ))
            }
        })
        .collect()
}
