//! WorthQueryFeatureDependsOn lowers to the dependency and refresh contracts.
use crate::facade_paths::{declaration, host};
use crate::grammar::field_selector::FieldSelector;
use crate::grammar::{unit_struct, unknown_key, value, visit_keys, Header, Once};
use crate::read_operation;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{DeriveInput, Expr, Type};

const DERIVE: &str = "WorthQueryFeatureDependsOn";
const KEYS: &[&str] = &[
    "schema",
    "identity",
    "feature",
    "key",
    "depends_on",
    "refresh",
    "output",
];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    unit_struct(input, DERIVE)?;
    let mut schema = Once::<Type>::new("schema");
    let mut identity = Once::<Expr>::new("identity");
    let mut feature = Once::<Type>::new("feature");
    let mut feature_key = Once::<FieldSelector>::new("key");
    let mut depends_on = Once::<Type>::new("depends_on");
    let mut refresh = Once::<Type>::new("refresh");
    let mut output = Once::<Type>::new("output");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "identity" => identity.set(meta, value(meta)?),
        "feature" => feature.set(meta, value(meta)?),
        "key" => feature_key.set(meta, value(meta)?),
        "depends_on" => depends_on.set(meta, value(meta)?),
        "refresh" => refresh.set(meta, value(meta)?),
        "output" => output.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let header = Header::new(input);
    let name = header.ident;
    let span = name.span();
    let schema = schema.required(span, DERIVE)?;
    let identity = identity.required(span, DERIVE)?;
    let feature = feature.required(span, DERIVE)?;
    let (key, key_value) = feature_key.required(span, DERIVE)?.resolve(None, span)?;
    let depends_on = depends_on.required(span, DERIVE)?;
    let refresh = refresh.required(span, DERIVE)?;
    let output = output.required(span, DERIVE)?;
    let (decl, host) = (declaration(), host());
    let program = quote!(#decl::application_program);
    let links = format_ident!("{name}Links");
    let access = quote! {
        read_entities: [#feature];
        read_relations: [#depends_on];
        read_derived_relations: [];
        read_component_sets: [];
        read_projected_component_sets: [];
    };
    let operation = read_operation::emit(&header, &links, &schema, &access);
    Ok(quote! {
        #operation
        impl #program::FeatureDependsOn<#schema> for #name {
            const IDENTITY: &'static str = #identity;
            type Feature = #feature;
            type DependsOn = #depends_on;
            type Key = #key;
            type LinksRead = #links;
            type Refresh = #refresh;

            fn depends_on() -> #decl::application_schema::ApplicationRelationRef<
                #schema, #depends_on, #feature, #feature,
            > {
                <#depends_on>::reference()
            }

            fn key() -> Self::Key {
                #key_value
            }

            fn refresh(feature: #program::FeatureKeyValue<#schema, Self>) -> #refresh {
                ::core::convert::From::from(feature)
            }
        }
        impl #host::primary_graph::WorthQueryFeatureRefresh<#schema> for #name {
            type Output = #output;
        }
    })
}
