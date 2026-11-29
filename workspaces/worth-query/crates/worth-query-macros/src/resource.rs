//! WorthQueryResource lowers to its existing declaration contract.
use crate::facade_paths::declaration;
use crate::grammar::{unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Expr, LitStr, Type};

const DERIVE: &str = "WorthQueryResource";
const KEYS: &[&str] = &[
    "schema",
    "identity",
    "access",
    "input",
    "result",
    "failure",
    "provider",
    "scope",
    "query_parameters",
];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut identity = Once::<LitStr>::new("identity");
    let mut access = Once::<Type>::new("access");
    let mut input_binding = Once::<Type>::new("input");
    let mut result = Once::<Type>::new("result");
    let mut failure = Once::<Type>::new("failure");
    let mut provider = Once::<Type>::new("provider");
    let mut scope = Once::<Expr>::new("scope");
    let mut query_parameters = Once::<Expr>::new("query_parameters");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "identity" => identity.set(meta, value(meta)?),
        "access" => access.set(meta, value(meta)?),
        "input" => input_binding.set(meta, value(meta)?),
        "result" => result.set(meta, value(meta)?),
        "failure" => failure.set(meta, value(meta)?),
        "provider" => provider.set(meta, value(meta)?),
        "scope" => scope.set(meta, value(meta)?),
        "query_parameters" => query_parameters.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let header = Header::new(input);
    let name = header.ident;
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let schema = schema.required(span, DERIVE)?;
    let identity = identity.required(span, DERIVE)?;
    let access = access.required(span, DERIVE)?;
    let input = input_binding.required(span, DERIVE)?;
    let result = result.required(span, DERIVE)?;
    let failure = failure.required(span, DERIVE)?;
    let provider = provider.required(span, DERIVE)?;
    let scope = scope.required(span, DERIVE)?;
    let query_parameters = query_parameters.required(span, DERIVE)?;
    let decl = declaration();
    Ok(quote! {
        impl #parameters #decl::portable_identity::WorthQueryPortableType for #name #arguments #constraints {
            const PORTABLE_TYPE_NAME: &'static str = #identity;
        }
        impl #parameters #decl::application_resource::ApplicationResourceBinding<#schema>
            for #name #arguments #constraints
        {
            type Access = #access;
            type InputBinding = #input;
            type ResultBinding = #result;
            type FailureBinding = #failure;
            type Provider = #provider;
            const IDENTITY: &'static str = #identity;

            fn scope(
                input: &#decl::application_resource::ApplicationResourceInput<#schema, Self>,
            ) -> <Self::Access as #decl::application_query::ApplicationQueryBinding<#schema>>::ScopeBinding {
                (#scope)(input)
            }

            fn parameters(
                input: &#decl::application_resource::ApplicationResourceInput<#schema, Self>,
            ) -> #decl::application_query::ApplicationQueryParameterSet<
                <Self::Access as #decl::application_query::ApplicationQueryBinding<#schema>>::Query
            > {
                (#query_parameters)(input)
            }
        }
    })
}
