//! WorthQueryContext lowers to the existing typed authoring API.
use crate::facade_paths::declaration;
use crate::grammar::{unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, LitStr, Type};

const DERIVE: &str = "WorthQueryContext";
const KEYS: &[&str] = &[
    "schema",
    "principal_binding",
    "mapping",
    "principal",
    "principal_identity",
    "principal_identity_binding",
    "idempotency_key",
    "idempotency_identity",
    "denial",
];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut principal_binding = Once::<Type>::new("principal_binding");
    let mut mapping = Once::<Type>::new("mapping");
    let mut principal = Once::<Type>::new("principal");
    let mut principal_identity = Once::<Type>::new("principal_identity");
    let mut principal_identity_binding = Once::<Type>::new("principal_identity_binding");
    let mut idempotency_key = Once::<Type>::new("idempotency_key");
    let mut idempotency_identity = Once::<LitStr>::new("idempotency_identity");
    let mut denial = Once::<Type>::new("denial");

    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "principal_binding" => principal_binding.set(meta, value(meta)?),
        "mapping" => mapping.set(meta, value(meta)?),
        "principal" => principal.set(meta, value(meta)?),
        "principal_identity" => principal_identity.set(meta, value(meta)?),
        "principal_identity_binding" => principal_identity_binding.set(meta, value(meta)?),
        "idempotency_key" => idempotency_key.set(meta, value(meta)?),
        "idempotency_identity" => idempotency_identity.set(meta, value(meta)?),
        "denial" => denial.set(meta, value(meta)?),

        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let header = Header::new(input);
    let name = header.ident;
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let schema = schema.required(span, DERIVE)?;
    let principal_binding = principal_binding.required(span, DERIVE)?;
    let mapping = mapping.required(span, DERIVE)?;
    let principal = principal.required(span, DERIVE)?;
    let principal_identity = principal_identity.required(span, DERIVE)?;
    let principal_identity_binding = principal_identity_binding.required(span, DERIVE)?;
    let idempotency_key = idempotency_key.required(span, DERIVE)?;
    let idempotency_identity = idempotency_identity.required(span, DERIVE)?;
    let denial = denial.required(span, DERIVE)?;

    let decl = declaration();
    let model = quote!(#decl::application_schema);
    Ok(quote! {
        impl #parameters #model::ApplicationBindingContext<#schema> for #name #arguments #constraints {
            type PrincipalBinding = #principal_binding;
            type Mapping = #mapping;
            type Principal = #principal;
            type PrincipalIdentity = #principal_identity;
            type PrincipalIdentityBinding = #principal_identity_binding;
            type IdempotencyKey = #idempotency_key;
            type DenialBinding = #denial;

            const IDEMPOTENCY_IDENTITY: &'static str = #idempotency_identity;

            fn principal_binding() -> #model::ApplicationPrincipalBindingRef<
                #schema, #principal_binding, #mapping, #principal, #principal_identity,
                #principal_identity_binding,
            > {
                <#principal_binding>::reference()
            }
        }
    })
}
