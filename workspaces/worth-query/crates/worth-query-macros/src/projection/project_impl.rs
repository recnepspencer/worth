//! Runtime projection and retained size use the same derived row fields.
use super::emit::query_bounds;
use super::grammar::ProjectionDeclaration;
use super::hygiene::ProjectionHygiene;
use crate::{facade_paths::host, grammar::Header};
use proc_macro2::TokenStream;
use quote::quote;
use syn::DeriveInput;

pub(super) fn project(
    input: &DeriveInput,
    projection: &ProjectionDeclaration,
    names: &ProjectionHygiene,
) -> TokenStream {
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (graph, row) = (host(), header.ident);
    let q_ty = &names.q_ty;
    let mut projection_generics = input.generics.clone();
    projection_generics.params.push(syn::parse_quote!(#q_ty));
    let (projection_parameters, _, _) = projection_generics.split_for_impl();
    let predicates = constraints
        .into_iter()
        .flat_map(|clause| &clause.predicates);
    let (schema_alias, q_ty, row_local) = (&names.schema_type, &names.q_ty, &names.row_local);
    let bounds = query_bounds(names);
    let members = projection
        .slots
        .iter()
        .map(|s| &s.member)
        .chain(projection.names.iter().map(|n| &n.member));
    quote! {
        impl #parameters #graph::primary_graph::KnownProjectedHeapBytes for #row #arguments #constraints {
            fn known_heap_bytes(&self) -> usize {
                0usize #(.saturating_add(#graph::primary_graph::KnownProjectedHeapBytes::known_heap_bytes(&self.#members)))*
            }
        }
        impl #projection_parameters #graph::primary_graph::WorthQueryApplicationProjection<#schema_alias, #q_ty> for #row #arguments
        where #bounds #(#predicates,)* {
            const PROJECTS_PERSISTENT_NAMES: bool = <#row #arguments>::PROJECTS_PERSISTENT_NAMES;
            const PROJECTS_GROUP_NAMES: bool = <#row #arguments>::PROJECTS_GROUP_NAMES;
            fn project(#row_local: &#graph::primary_graph::WorthQueryApplicationProjectionRow<'_, #schema_alias, #q_ty>) -> ::core::result::Result<Self, #graph::primary_graph::WorthQueryApplicationProjectionDenial> {
                Self::project_row(#row_local)
            }
            fn projected_heap_bytes(&self) -> usize {
                <#row #arguments as #graph::primary_graph::KnownProjectedHeapBytes>::known_heap_bytes(self)
            }
        }
    }
}
