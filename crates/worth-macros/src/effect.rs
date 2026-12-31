//! Declarative derives for effects, shared calculations, and host-bound invariants:
//! - `#[derive(WorthEffect)]`
//! - `#[derive(WorthShared)]`
//! - `#[derive(WorthBoundInvariant)]`

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::attr::{Attrs, Entry, Value};
use crate::fields::named_fields;
use crate::rules::{parse_follows, scope_expr};

fn u64_expr(entry: &Entry) -> Result<TokenStream> {
    match &entry.value {
        Value::Int(lit) => Ok(quote!(#lit)),
        Value::Path(path) => Ok(quote!(#path)),
        Value::Flag
        | Value::Str(_)
        | Value::Float(_)
        | Value::Call(_)
        | Value::Paths(_)
        | Value::Types(_)
        | Value::Expr(_)
        | Value::Partitioned(..)
        | Value::GlobalBarrier(_)
        | Value::List(_) => Err(Error::new(
            entry.span(),
            format!("write `{} = <u64 literal or const>`", entry.key()),
        )),
    }
}

/// `#[derive(WorthBinaryValue, WorthEffect)] #[worth(name = "...", destination = 7, operation = 1)]`
pub(crate) fn derive_effect(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let dest = u64_expr(&attrs.required("destination", "an effect")?)?;
    let op = u64_expr(&attrs.required("operation", "an effect")?)?;
    // Shared with `#[derive(WorthBinaryValue)]`.
    let _ = attrs.take("name")?;
    let _ = attrs.take("version")?;
    let _ = attrs.flag("structural")?;
    let _ = attrs.take("opaque")?;
    attrs.finish("name, version, structural, opaque, destination, operation")?;
    Ok(quote! {
        impl ::worth_query_decl::lowering::WorthEffect for #ident {
            const DESTINATION: u64 = #dest;
            const OPERATION: u64 = #op;
        }
    })
}

/// `#[derive(WorthBinaryValue, WorthShared)] #[worth(name = "...", output = Option<u64>, version = 1)]`
pub(crate) fn derive_shared(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let output = attrs
        .required("output", "a shared calculation")?
        .path()?
        .clone();
    let version = attrs.version()?;
    // Shared with `#[derive(WorthBinaryValue)]`.
    let _ = attrs.take("name")?;
    let _ = attrs.flag("structural")?;
    let _ = attrs.take("opaque")?;
    attrs.finish("name, version, structural, opaque, output")?;
    Ok(quote! {
        impl ::worth_query_decl::lowering::WorthShared for #ident {
            type Output = #output;
            const VERSION: u16 = #version;
        }
    })
}

/// `#[derive(WorthBoundInvariant)] #[worth(name = "...", on = Entity, scope = ..., follows(...))]`
pub(crate) fn derive_bound_invariant(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    if !named_fields(&input, "bound invariant")?.is_empty() {
        return Err(Error::new(
            ident.span(),
            "a bound invariant is a unit struct",
        ));
    }
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let name = attrs.name("acme.bound_invariant")?;
    let on = attrs.required("on", "a bound invariant")?.path()?.clone();
    let scope = match attrs.take("scope")? {
        Some(entry) => scope_expr(&entry, false)?,
        None => quote!(::worth_query_decl::Scope::table()),
    };
    let follows = parse_follows(attrs.take("follows")?)?;
    attrs.finish("name, on, scope, follows(..)")?;
    Ok(quote! {
        impl ::worth_query_decl::lowering::WorthBoundInvariant for #ident {
            const NAME: &'static str = #name;
            type Entity = #on;
            const FOLLOWS: &'static [::worth_query_decl::lowering::Follow<Self::Entity>] = #follows;
            fn prepare_scope(
                changed: ::worth_query_decl::lowering::ChangedKey<'_, Self::Entity>,
            ) -> ::worth_query_decl::Scope<Self::Entity> {
                let _ = changed;
                #scope
            }
        }
        impl ::worth_query_decl::lowering::WorthRule for #ident {
            const RULE: ::worth_query_decl::lowering::RuleDecl =
                ::worth_query_decl::lowering::RuleDecl::bound_invariant::<Self>();
        }
    })
}
