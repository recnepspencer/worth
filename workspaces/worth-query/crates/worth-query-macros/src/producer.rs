//! WorthQueryProducer lowers to its existing declaration contract.
use crate::facade_paths::host;
use crate::grammar::{type_list, unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Expr, Type};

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
    "ownership",
    "predecessor_reads",
    "fresh_evaluation",
    "merge_only",
    "settled_upstream_families",
    "authored_source_managed_index_reads",
    "prior_committed_output_index_reads",
    "settled_parent_basis_index_reads",
];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut identity = Once::<Expr>::new("identity");
    let mut operation = Once::<Type>::new("operation");
    let mut family = Once::<Type>::new("family");
    let mut provider = Once::<Type>::new("provider");
    let mut role = Once::<Type>::new("role");
    let mut applicability = Once::<Expr>::new("applicability");
    let mut invariants = Once::<Expr>::new("invariants");
    let mut reuse = Once::<Expr>::new("reuse");
    let mut ownership = Once::<Expr>::new("ownership");
    let mut predecessor_reads = Once::<Expr>::new("predecessor_reads");
    let mut upstream = Once::<Expr>::new("settled_upstream_families");
    let mut merge_only = Once::<Expr>::new("merge_only");
    let mut fresh_evaluation = Once::<Expr>::new("fresh_evaluation");
    let mut authored_source = Once::new("authored_source_managed_index_reads");
    let mut prior_committed_output = Once::new("prior_committed_output_index_reads");
    let mut settled_parent = Once::new("settled_parent_basis_index_reads");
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
        "ownership" => ownership.set(meta, value(meta)?),
        "predecessor_reads" => predecessor_reads.set(meta, value(meta)?),
        "settled_upstream_families" => upstream.set(meta, value(meta)?),
        "authored_source_managed_index_reads" => authored_source.set(meta, type_list(meta)?),
        "prior_committed_output_index_reads" => prior_committed_output.set(meta, type_list(meta)?),
        "settled_parent_basis_index_reads" => settled_parent.set(meta, type_list(meta)?),
        "merge_only" => merge_only.set(meta, value(meta)?),
        "fresh_evaluation" => fresh_evaluation.set(meta, value(meta)?),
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
    let contribution = quote!(#host::application_contribution);
    let ownership = ownership.optional().map(|ownership| {
        quote! {
            const OWNERSHIP: #contribution::ProducerPublicationOwnership = #ownership;
        }
    });
    let predecessor_reads = predecessor_reads.optional().map(|reads| {
        quote! {
            const PREDECESSOR_READS: ::core::option::Option<
                #contribution::WorthQueryProducerObservationReadContract<#schema>,
            > = ::core::option::Option::Some(#reads);
        }
    });
    let fresh_evaluation = fresh_evaluation.optional().map(|value| {
        quote! { const FRESH_EVALUATION: bool = #value; }
    });
    let merge_only = merge_only.optional().map(|value| {
        quote! { const MERGE_ONLY: bool = #value; }
    });
    let upstream = upstream.optional().map(|families| {
        quote! { const SETTLED_UPSTREAM_FAMILIES: &'static [&'static str] = #families; }
    });
    let index_reads = [
        (quote!(authored_source), authored_source.optional()),
        (
            quote!(prior_committed_output),
            prior_committed_output.optional(),
        ),
        (quote!(settled_parent), settled_parent.optional()),
    ]
    .into_iter()
    .flat_map(|(basis, parents)| {
        let schema = &schema;
        let contribution = &contribution;
        parents.into_iter().flatten().map(move |parent| {
            quote!(#contribution::WorthQueryProducerManagedIndexRead::#basis::<#schema, #parent>())
        })
    });
    Ok(quote! {
        impl #parameters #contribution::WorthQueryApplicationProducerBinding<#schema>
            for #name #arguments #constraints
        {
            type Operation = #operation;
            type OutputFamily = #family;
            type Provider = #provider;
            type OutputRole = #role;
            const IDENTITY: &'static str = #identity;
            const APPLICABILITY: &'static [#contribution::WorthQueryProducerApplicability] =
                #applicability;
            const REQUIRED_INVARIANTS: &'static [#contribution::WorthQueryProducerInvariantRequirement] =
                #invariants;
            const REUSE_POLICY: &'static str = #reuse;
            #ownership
            #predecessor_reads
            #fresh_evaluation
            #merge_only
            #upstream
            const MANAGED_INDEX_READS: &'static [#contribution::WorthQueryProducerManagedIndexRead] =
                &[#(#index_reads),*];
        }
    })
}
