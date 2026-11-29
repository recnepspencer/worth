//! WorthQueryFeature lowers to the existing typed authoring API.
use crate::facade_paths::declaration;
use crate::grammar::{type_list, unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, LitStr, Type};

const DERIVE: &str = "WorthQueryFeature";
const KEYS: &[&str] = &[
    "schema",
    "identity",
    "inputs",
    "queries",
    "provides",
    "actions",
    "outputs",
    "artifacts",
    "collections",
    "computations",
];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut identity = Once::<LitStr>::new("identity");
    let mut inputs = Once::<Type>::new("inputs");
    let mut queries = Once::<Vec<Type>>::new("queries");
    let mut provides = Once::<Vec<Type>>::new("provides");
    let mut actions = Once::<Vec<Type>>::new("actions");
    let mut outputs = Once::<Type>::new("outputs");
    let mut artifacts = Once::<Vec<Type>>::new("artifacts");
    let mut collections = Once::<Vec<Type>>::new("collections");
    let mut computations = Once::<Vec<Type>>::new("computations");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "identity" => identity.set(meta, value(meta)?),
        "inputs" => inputs.set(meta, value(meta)?),
        "queries" => queries.set(meta, type_list(meta)?),
        "provides" => provides.set(meta, type_list(meta)?),
        "actions" => actions.set(meta, type_list(meta)?),
        "outputs" => outputs.set(meta, value(meta)?),
        "artifacts" => artifacts.set(meta, type_list(meta)?),
        "collections" => collections.set(meta, type_list(meta)?),
        "computations" => computations.set(meta, type_list(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let header = Header::new(input);
    let name = header.ident;
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let schema = schema.required(span, DERIVE)?;
    let identity = identity.required(span, DERIVE)?;
    let queries = queries.optional().unwrap_or_default();
    let provides = provides.optional().unwrap_or_default();
    let actions = actions
        .optional()
        .unwrap_or_default()
        .into_iter()
        .map(action)
        .collect::<syn::Result<Vec<_>>>()?;
    let artifacts = artifacts.optional().unwrap_or_default();
    let collections = collections.optional().unwrap_or_default();
    let computations = computations.optional().unwrap_or_default();
    let decl = declaration();
    let program = quote!(#decl::application_program);
    let inputs = inputs.optional().map_or_else(
        || quote!(#program::ApplicationFeatureInputLeaf),
        |inputs| quote!(#inputs),
    );
    let outputs = outputs.optional().map_or_else(
        || quote!(#program::ApplicationNoOutputGraph),
        |outputs| quote!(#outputs),
    );
    let model = quote!(#decl::application_schema);
    let (action_bindings, deliveries): (Vec<_>, Vec<_>) = actions.into_iter().unzip();
    Ok(quote! {
        impl #parameters #program::ApplicationFeature<#schema> for #name #arguments #constraints {
            type Inputs = #inputs;
            const IDENTITY: &'static str = #identity;
        }

        impl #parameters #program::ApplicationFeatureDefinition<#schema> for #name #arguments #constraints {
            type Outputs = #outputs;

            fn declare_members(
                schema: #model::ApplicationSchemaDeclarationBuilder<#schema>,
            ) -> #model::ApplicationSchemaDeclarationBuilder<#schema> {
                schema.in_feature(#identity, Self::members)
            }

            fn members(
                schema: #model::ApplicationSchemaDeclarationBuilder<#schema>,
            ) -> #model::ApplicationSchemaDeclarationBuilder<#schema> {
                schema #(.query::<#queries>())*
            }

            fn feature_specs() -> ::std::vec::Vec<#program::ApplicationFeatureSpec> {
                ::std::vec![#program::ApplicationFeatureSpec::root::<#schema, Self>()
                    #(.provides::<#provides>())*
                    #(.action::<#action_bindings, #deliveries>().finish_action())*
                    #(.derived_artifact::<#artifacts>())*
                    #(.derived_collection::<#collections>())*
                    #(.managed_computation::<#computations>())*
                    .finish()]
            }
        }
    })
}

fn action(pair: Type) -> syn::Result<(Type, Type)> {
    if let Type::Tuple(pair) = &pair
        && pair.elems.len() == 2
    {
        return Ok((pair.elems[0].clone(), pair.elems[1].clone()));
    }
    Err(syn::Error::new_spanned(
        pair,
        "an action is a (Binding, Delivery) type pair",
    ))
}
