//! Runtime projection and retained size use the same derived row fields.
use super::emit::query_bounds;
use super::grammar::{ProjectionDeclaration, SlotKind};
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
    let field_bytes = |member: &syn::Ident| quote!(#graph::primary_graph::KnownProjectedHeapBytes::known_heap_bytes(&self.#member));
    let heap_bytes = projection
        .slots
        .iter()
        .map(|slot| match &slot.kind {
            SlotKind::OneOf(group) => super::one_of::heap_bytes(&slot.member, group),
            _ => field_bytes(&slot.member),
        })
        .chain(
            projection
                .names
                .iter()
                .map(|name| field_bytes(&name.member)),
        );
    quote! {
        impl #parameters #graph::primary_graph::KnownProjectedHeapBytes for #row #arguments #constraints {
            fn known_heap_bytes(&self) -> usize {
                0usize #(.saturating_add(#heap_bytes))*
            }
        }
        impl #projection_parameters #graph::primary_graph::WorthQueryApplicationProjection<#schema_alias, #q_ty> for #row #arguments
        where #bounds #(#predicates,)* {
            const NAME_REQUIREMENT: #graph::primary_graph::ProjectionNameRequirement =
                <<Self as #graph::primary_graph::DerivedProjectionNames>::Names
                    as #graph::primary_graph::ProjectionNames>::REQUIREMENT;
            fn project(#row_local: &#graph::primary_graph::WorthQueryApplicationProjectionRow<'_, #schema_alias, #q_ty>) -> ::core::result::Result<Self, #graph::primary_graph::WorthQueryApplicationProjectionDenial> {
                Self::project_row(#row_local)
            }
            fn projected_heap_bytes(&self) -> usize {
                <#row #arguments as #graph::primary_graph::KnownProjectedHeapBytes>::known_heap_bytes(self)
            }
        }
    }
}
