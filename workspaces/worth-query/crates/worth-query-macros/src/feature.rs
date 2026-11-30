//! WorthQueryFeature lowers to the existing typed authoring API.
//!
//! `locality_and_change = (Scope, Shape)` gives every declared action one
//! contract. `readiness = Row::COL.field` declares the feature's delivery
//! field, and `required_pair(initial = P, preserve = Q)` its coupled producers,
//! published as the alias `{Feature}RequiredPair`.
use crate::facade_paths::declaration;
use crate::grammar::{type_list, unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Expr, Type};

mod readiness;
use readiness::RequiredPair;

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
    "locality_and_change",
    "readiness",
    "required_pair",
];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut identity = Once::<Expr>::new("identity");
    let mut inputs = Once::<Type>::new("inputs");
    let mut queries = Once::<Vec<Type>>::new("queries");
    let mut provides = Once::<Vec<Type>>::new("provides");
    let mut actions = Once::<Vec<Type>>::new("actions");
    let mut outputs = Once::<Type>::new("outputs");
    let mut artifacts = Once::<Vec<Type>>::new("artifacts");
    let mut collections = Once::<Vec<Type>>::new("collections");
    let mut computations = Once::<Vec<Type>>::new("computations");
    let mut locality_and_change = Once::<Type>::new("locality_and_change");
    let mut readiness = Once::<Expr>::new("readiness");
    let mut required_pair = Once::<RequiredPair>::new("required_pair");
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
        "locality_and_change" => locality_and_change.set(meta, value(meta)?),
        "readiness" => readiness.set(meta, value(meta)?),
        "required_pair" => required_pair.set(meta, RequiredPair::parse(meta)?),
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
        .map(|action| pair(action, "an action is a (Binding, Delivery) type pair"))
        .collect::<syn::Result<Vec<_>>>()?;
    locality_and_change.refuse_unless(!actions.is_empty(), "a feature without actions")?;
    let locality_and_change = locality_and_change
        .optional()
        .map(|contract| {
            let (scope, shape) = pair(
                contract,
                "`locality_and_change` is a (Scope, Shape) type pair",
            )?;
            Ok::<_, syn::Error>(quote!(.locality_and_change::<#scope, #shape>()))
        })
        .transpose()?;
    let artifacts = artifacts.optional().unwrap_or_default();
    let collections = collections.optional().unwrap_or_default();
    let computations = computations.optional().unwrap_or_default();
    let required_pair = required_pair.optional();
    let pair_spec = required_pair.as_ref().map(|_| {
        let alias = RequiredPair::alias(&header);
        quote!(.required_pair::<#alias #arguments>())
    });
    let readiness = readiness::emit(&header, &schema, readiness.optional(), required_pair)?;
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
                    #(.action::<#action_bindings, #deliveries>() #locality_and_change .finish_action())*
                    #(.derived_artifact::<#artifacts>())*
                    #(.derived_collection::<#collections>())*
                    #(.managed_computation::<#computations>())*
                    #pair_spec
                    .finish()]
            }
        }

        #readiness
    })
}

fn pair(declared: Type, expected: &str) -> syn::Result<(Type, Type)> {
    if let Type::Tuple(pair) = &declared
        && pair.elems.len() == 2
    {
        return Ok((pair.elems[0].clone(), pair.elems[1].clone()));
    }
    Err(syn::Error::new_spanned(declared, expected))
}
