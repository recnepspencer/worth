//! WorthQueryDerived lowers to the existing typed authoring API.
use crate::facade_paths::declaration;
use crate::grammar::{unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Expr, Ident, LitBool, LitStr, Type};

const DERIVE: &str = "WorthQueryDerived";
const KEYS: &[&str] = &[
    "schema",
    "feature",
    "identity",
    "output",
    "locality",
    "retention",
    "succession",
    "required",
    "producer_family",
    "dependencies",
    "reuse",
    "stopped",
    "aspect_filtered",
    "delta_threshold",
];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut feature = Once::<Type>::new("feature");
    let mut identity = Once::<LitStr>::new("identity");
    let mut output = Once::<Type>::new("output");
    let mut locality = Once::<Type>::new("locality");
    let mut retention = Once::<Ident>::new("retention");
    let mut succession = Once::<Ident>::new("succession");
    let mut required = Once::<LitBool>::new("required");
    let mut producer_family = Once::<LitStr>::new("producer_family");
    let mut dependencies = Once::<Expr>::new("dependencies");
    let mut reuse = Once::<LitStr>::new("reuse");
    let mut stopped = Once::<LitStr>::new("stopped");
    let mut aspect_filter = Once::<Expr>::new("aspect_filtered");
    let mut threshold = Once::<(Expr, Expr)>::new("delta_threshold");

    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "feature" => feature.set(meta, value(meta)?),
        "identity" => identity.set(meta, value(meta)?),
        "output" => output.set(meta, value(meta)?),
        "locality" => locality.set(meta, value(meta)?),
        "retention" => retention.set(meta, value(meta)?),
        "succession" => succession.set(meta, value(meta)?),
        "required" => required.set(meta, value(meta)?),
        "producer_family" => producer_family.set(meta, value(meta)?),
        "dependencies" => dependencies.set(meta, value(meta)?),
        "reuse" => reuse.set(meta, value(meta)?),
        "stopped" => stopped.set(meta, value(meta)?),
        "aspect_filtered" => aspect_filter.set(meta, value(meta)?),
        "delta_threshold" => threshold.set(meta, delta_threshold(meta)?),

        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let header = Header::new(input);
    let name = header.ident;
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let schema = schema.required(span, DERIVE)?;
    let feature = feature.required(span, DERIVE)?;
    let identity = identity.required(span, DERIVE)?;
    let output = output.required(span, DERIVE)?;
    let locality = locality.required(span, DERIVE)?;
    let retention = retention.required(span, DERIVE)?;
    let succession = succession.required(span, DERIVE)?;
    let required = required.required(span, DERIVE)?;
    let producer_family = producer_family.required(span, DERIVE)?;
    let dependencies = dependencies
        .optional()
        .unwrap_or_else(|| syn::parse_quote!(&[]));
    let reuse = reuse.required(span, DERIVE)?;
    let stopped = stopped.required(span, DERIVE)?;

    let decl = declaration();
    let program = quote!(#decl::application_program);
    aspect_filter.refuse_unless(!threshold.is_set(), "a delta threshold condition")?;
    let configuration = aspect_filter
        .optional()
        .map(|filter| quote!(builder.aspect_filtered(#filter)))
        .or_else(|| {
            threshold.optional().map(|(dependency, threshold)| {
            quote!(::core::result::Result::Ok(builder.delta_threshold(#dependency, #threshold)))
        })
        });
    let conditional = configuration.map(|operation| {
        let builder = quote!(#decl::conditional::WorthQueryPortableConditionalNodeBuilder);
        let vis = header.visibility;
        quote! {
            impl #parameters #name #arguments #constraints {
                /// Applies this artifact's declared condition to its computation node.
                #vis fn conditional_evaluation(builder: #builder) -> ::core::result::Result<#builder, &'static str> {
                    #operation
                }
            }
        }
    });
    Ok(quote! {
        impl #parameters #program::ApplicationDerivedArtifact<#schema, #feature>
            for #name #arguments #constraints
        {
            type Output = #output;
            type Locality = #locality;
            const IDENTITY: &'static str = #identity;
            const RETENTION: #program::ApplicationArtifactRetention = #program::ApplicationArtifactRetention::#retention;
            const SUCCESSION: #program::ApplicationArtifactSuccession = #program::ApplicationArtifactSuccession::#succession;
            const REQUIRED: bool = #required;
            const PRODUCER_FAMILY: &'static str = #producer_family;
            const DEPENDENCIES: &'static [#program::ApplicationArtifactDependency] = #dependencies;
            const REUSE_RULE: &'static str = #reuse;
            const STOPPED_OUTCOME: &'static str = #stopped;
        }
        #conditional
    })
}

fn delta_threshold(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<(Expr, Expr)> {
    let content;
    syn::parenthesized!(content in meta.input);
    let dependency = content.parse()?;
    content.parse::<syn::Token![,]>()?;
    let threshold = content.parse()?;
    if content.peek(syn::Token![,]) {
        content.parse::<syn::Token![,]>()?;
    }
    if !content.is_empty() {
        return Err(content.error("delta_threshold expects a dependency and a threshold"));
    }
    Ok((dependency, threshold))
}
