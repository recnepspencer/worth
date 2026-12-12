//! `#[derive(WorthAction)]`: a typed write and the rows it may touch.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::ability_expr::{ability, domain_slot};
use crate::attr::{Attrs, Value};
use crate::fields::{emit_row, named_fields};

const KEYS: &str =
    "action, version, writes(..), effect, fresh_auth(..), requires, quorum, bypassable_by";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let mut fields = named_fields(&input, "action")?;
    attrs.expand_named("action")?;
    let name = attrs.name("action", "acme.open_account")?;
    let version = attrs.version()?;
    let writes = match attrs.take("writes")? {
        Some(entry) => entry.names()?,
        None => {
            return Err(Error::new(
                attrs.span(),
                "an action declares the rows it may write: add `writes(Entity, ...)`; each written row is authorized by the program's BranchAuthorization",
            ))
        }
    };
    let mut posture = TokenStream::new();
    if let Some(entry) = attrs.take("effect")? {
        match entry.word()?.as_str() {
            "pure" => {}
            "external" => posture.extend(quote!(.external_effect())),
            _ => {
                return Err(Error::new(
                    entry.span(),
                    "effect is `pure` (only writes rows) or `external` (sends something outside the home, so it is refused on speculative refs)",
                ))
            }
        }
    }
    if let Some(entry) = attrs.take("fresh_auth")? {
        posture.extend(fresh_auth(&entry)?);
    }
    if let Some(entry) = attrs.take("requires")? {
        let required = ability(entry.path()?)?;
        posture.extend(quote!(.requires(#required)));
    }
    if let Some(entry) = attrs.take("quorum")? {
        let quorum = entry.path()?;
        posture.extend(quote!(.quorum(#quorum)));
        if let Some(entry) = attrs.take("bypassable_by")? {
            let bypass = domain_slot(entry.path()?)?;
            posture.extend(quote!(.bypassable_by(#bypass)));
        }
    }
    attrs.finish(KEYS)?;
    let ident = &input.ident;
    let row = emit_row(ident, &name, version, &mut fields)?;
    let (rows, field_writes) = written(ident, &writes)?;
    let writes = rows;
    Ok(quote! {
        #row
        impl ::worth_query_decl::WorthAction for #ident {
            const ACTION: ::worth_query_decl::ActionDecl = ::worth_query_decl::ActionDecl::new(
                <Self as ::worth_query_decl::WorthRow>::ROW_NAME,
                <Self as ::worth_query_decl::WorthRow>::VERSION,
            )
            .fields(<Self as ::worth_query_decl::WorthRow>::FIELDS)
            .writes(&[#(<#writes as ::worth_query_decl::WorthRow>::ROW_NAME),*])
            #posture;
        }
        #field_writes
    })
}

/// The rows `writes(..)` names, and the write impls: `Writes<Row>` and every
/// field for a whole row, `WritesField<Entity, F>` alone for a field
/// (`Entity::FIELD`). A row named both ways, or twice whole, is refused.
fn written(action: &syn::Ident, writes: &[syn::Path]) -> Result<(Vec<syn::Path>, TokenStream)> {
    let key = |path: &syn::Path| quote!(#path).to_string();
    let (mut rows, mut whole, mut parted) = (Vec::new(), Vec::new(), Vec::new());
    let mut impls = TokenStream::new();
    for path in writes {
        let field = path.segments.len() > 1
            && path.segments.last().is_some_and(|last| {
                let name = last.ident.to_string();
                name.chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            });
        let entity = match field {
            true => {
                let mut entity = path.clone();
                entity.segments.pop();
                entity.segments.pop_punct();
                impls.extend(quote! {
                    impl ::worth_query_decl::WritesField<#entity, { #path.position() }> for #action {}
                });
                parted.push(key(&entity));
                entity
            }
            false => {
                impls.extend(quote! {
                    impl ::worth_query_decl::Writes<#path> for #action {}
                    impl<const F: u16> ::worth_query_decl::WritesField<#path, F> for #action {}
                });
                if whole.contains(&key(path)) {
                    return Err(Error::new_spanned(
                        path,
                        "this row is already written whole",
                    ));
                }
                whole.push(key(path));
                path.clone()
            }
        };
        if !rows.iter().any(|row: &syn::Path| key(row) == key(&entity)) {
            rows.push(entity);
        }
    }
    if let Some(both) = rows
        .iter()
        .find(|row| whole.contains(&key(row)) && parted.contains(&key(row)))
    {
        return Err(Error::new_spanned(
            both,
            "a row is written whole (`Entity`) or field by field (`Entity::FIELD`), not both",
        ));
    }
    Ok((rows, impls))
}

/// `fresh_auth(max_age_secs = 300, single_use)`: the step-up policy every
/// run must satisfy.
fn fresh_auth(entry: &crate::attr::Entry) -> Result<TokenStream> {
    let entries = entry.list("fresh_auth(max_age_secs = 300, single_use)")?;
    let mut max_age = None;
    let mut single_use = TokenStream::new();
    let mut seen = Vec::new();
    for inner in entries {
        let key = inner.key();
        if seen.contains(&key) {
            return Err(Error::new(
                inner.span(),
                format!("`{key}` is given twice in `fresh_auth(..)`"),
            ));
        }
        seen.push(key);
        match (inner.key().as_str(), &inner.value) {
            ("max_age_secs", _) => {
                let seconds: u64 = inner.int()?;
                let micros = seconds.checked_mul(1_000_000).filter(|&micros| micros > 0).ok_or_else(|| {
                    Error::new(inner.span(), "max_age_secs is a positive number of seconds that fits in microseconds")
                })?;
                max_age = Some(micros);
            }
            ("single_use", Value::Flag) => single_use = quote!(.single_use()),
            _ => {
                return Err(Error::new(
                    inner.span(),
                    "fresh_auth accepts `max_age_secs = N` and `single_use`",
                ))
            }
        }
    }
    let micros = max_age.ok_or_else(|| {
        Error::new(
            entry.span(),
            "a step-up states how fresh the authentication must be: add `max_age_secs = N`",
        )
    })?;
    Ok(quote!(.fresh_auth(::worth_query_decl::AuthChallengePolicy::new(#micros) #single_use)))
}
