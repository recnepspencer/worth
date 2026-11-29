//! WorthQueryProgram lowers to the existing typed authoring API.
use crate::facade_paths::declaration;
use crate::grammar::{unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, LitStr, Type};

const DERIVE: &str = "WorthQueryProgram";
const KEYS: &[&str] = &["schema", "identity", "contributions", "features", "rules"];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut identity = Once::<LitStr>::new("identity");
    let mut contributions = Once::<Type>::new("contributions");
    let mut features = Once::<Type>::new("features");
    let mut rules = Once::<Type>::new("rules");

    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "identity" => identity.set(meta, value(meta)?),
        "contributions" => contributions.set(meta, value(meta)?),
        "features" => features.set(meta, value(meta)?),
        "rules" => rules.set(meta, value(meta)?),

        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let header = Header::new(input);
    let name = header.ident;
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let schema = schema.required(span, DERIVE)?;
    let identity = identity.required(span, DERIVE)?;
    let contributions = contributions.required(span, DERIVE)?;
    let features = features.required(span, DERIVE)?;
    let rules = rules.required(span, DERIVE)?;

    let decl = declaration();
    let program = quote!(#decl::application_program);
    Ok(quote! {
        impl #parameters #program::ApplicationProgramDefinition<#schema> for #name #arguments #constraints {
            type Contributions = #contributions;
            type Outputs = #program::ApplicationProgramOutputs<
                <#features as #program::ApplicationFeatureDefinition<#schema>>::Outputs,
            >;
            type Rules = #rules;
            const IDENTITY: #program::ApplicationProgramIdentity =
                #program::ApplicationProgramIdentity::new(#identity);

            fn feature_specs() -> ::std::vec::Vec<#program::ApplicationFeatureSpec> {
                <#features as #program::ApplicationFeatureDefinition<#schema>>::feature_specs()
            }
        }
    })
}
