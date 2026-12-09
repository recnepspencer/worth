//! `#[derive(WorthAction)]`: a typed write and the rows it may touch.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::attr::{Attrs, Value};
use crate::fields::{emit_row, named_fields};

const KEYS: &str = "action, version, writes(..), effect, fresh_auth(..)";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let mut fields = named_fields(&input, "action")?;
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
    attrs.finish(KEYS)?;
    let ident = &input.ident;
    let row = emit_row(ident, &name, version, &mut fields)?;
    Ok(quote! {
        #row
        impl ::worth_query_decl::WorthAction for #ident {
            const ACTION: ::worth_query_decl::ActionDecl = ::worth_query_decl::ActionDecl::new(
                <Self as ::worth_query_decl::WorthRow>::NAME,
                <Self as ::worth_query_decl::WorthRow>::VERSION,
            )
            .fields(<Self as ::worth_query_decl::WorthRow>::FIELDS)
            .writes(&[#(<#writes as ::worth_query_decl::WorthRow>::NAME),*])
            #posture;
        }
    })
}

/// `fresh_auth(max_age_secs = 300, single_use)`: the step-up policy every
/// run must satisfy.
fn fresh_auth(entry: &crate::attr::Entry) -> Result<TokenStream> {
    let Value::List(entries) = &entry.value else {
        return Err(Error::new(
            entry.span(),
            "write `fresh_auth(max_age_secs = 300)`, optionally with `single_use`",
        ));
    };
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
