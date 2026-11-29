//! WorthQueryProducer lowers to its existing declaration contract.
use crate::facade_paths::host;
use crate::grammar::{unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Expr, LitStr, Type};

const DERIVE: &str = "WorthQueryProducer";
const KEYS: &[&str] = &[
    "schema",
    "identity",
    "operation",
    "family",
    "provider",
    "role",
    "applicability",
    "invariants",
    "reuse",
];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut identity = Once::<LitStr>::new("identity");
    let mut operation = Once::<Type>::new("operation");
    let mut family = Once::<Type>::new("family");
    let mut provider = Once::<Type>::new("provider");
    let mut role = Once::<Type>::new("role");
    let mut applicability = Once::<Expr>::new("applicability");
    let mut invariants = Once::<Expr>::new("invariants");
    let mut reuse = Once::<LitStr>::new("reuse");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "identity" => identity.set(meta, value(meta)?),
        "operation" => operation.set(meta, value(meta)?),
        "family" => family.set(meta, value(meta)?),
        "provider" => provider.set(meta, value(meta)?),
        "role" => role.set(meta, value(meta)?),
        "applicability" => applicability.set(meta, value(meta)?),
        "invariants" => invariants.set(meta, value(meta)?),
        "reuse" => reuse.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let header = Header::new(input);
    let name = header.ident;
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let schema = schema.required(span, DERIVE)?;
    let identity = identity.required(span, DERIVE)?;
    let operation = operation.required(span, DERIVE)?;
    let family = family.required(span, DERIVE)?;
    let provider = provider.required(span, DERIVE)?;
    let role = role.required(span, DERIVE)?;
    let applicability = applicability.required(span, DERIVE)?;
    let invariants = invariants
        .optional()
        .unwrap_or_else(|| syn::parse_quote!(&[]));
    let reuse = reuse.required(span, DERIVE)?;
    let host = host();
    Ok(quote! {
        impl #parameters #host::application_contribution::WorthQueryApplicationProducerBinding<#schema>
            for #name #arguments #constraints
        {
            type Operation = #operation;
            type OutputFamily = #family;
            type Provider = #provider;
            type OutputRole = #role;
            const IDENTITY: &'static str = #identity;
            const APPLICABILITY: &'static [#host::application_contribution::WorthQueryProducerApplicability] =
                #applicability;
            const REQUIRED_INVARIANTS: &'static [#host::application_contribution::WorthQueryProducerInvariantRequirement] =
                #invariants;
            const REUSE_POLICY: &'static str = #reuse;
        }
    })
}
