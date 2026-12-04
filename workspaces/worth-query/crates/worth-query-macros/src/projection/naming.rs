//! Naming dependencies of a derived projection and its nested rows.
use super::grammar::{ProjectionDeclaration, SlotKind, Traversal};
use crate::{facade_paths::host, grammar::Header};
use proc_macro2::TokenStream;
use quote::quote;
use syn::DeriveInput;

pub(super) fn projects_names(
    input: &DeriveInput,
    projection: &ProjectionDeclaration,
) -> TokenStream {
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (graph, row) = (host(), header.ident);
    let naming = if projection.names.iter().any(|name| name.group) {
        quote!(#graph::primary_graph::DerivedGroupNames)
    } else if projection.names.is_empty() {
        quote!(#graph::primary_graph::DerivedNoNames)
    } else {
        quote!(#graph::primary_graph::DerivedEntityNames)
    };
    let naming = projection
        .slots
        .iter()
        .fold(naming, |own, slot| match &slot.kind {
            SlotKind::Relation(Traversal { child, .. }) => quote!(
                <#own as #graph::primary_graph::ProjectionNames>::Including<
                    <#child as #graph::primary_graph::DerivedProjectionNames>::Names
                >
            ),
            SlotKind::Field { .. } | SlotKind::OneOf(_) => own,
        });
    quote! {
        impl #parameters #graph::primary_graph::DerivedProjectionNames for #row #arguments #constraints {
            type Names = #naming;
        }
    }
}
