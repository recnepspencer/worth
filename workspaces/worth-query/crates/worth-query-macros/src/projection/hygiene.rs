//! Fresh def-site (`mixed_site`) identifiers for `#[derive(WorthQueryProjection)]` / `WorthQueryRow`.
use super::grammar::{ProjectionDeclaration, SlotKind};
use crate::hygiene::{collect_stream_idents, fresh_ident};
use proc_macro2::{Span, TokenStream};
use quote::ToTokens;
use std::collections::BTreeSet;
use syn::{DeriveInput, Ident};

pub(super) struct ProjectionHygiene {
    pub(super) schema_type: TokenStream,
    pub(super) root_type: TokenStream,
    pub(super) q_ty: Ident,
    pub(super) b_ty: Ident,
    pub(super) row_local: Ident,
    pub(super) related_local: Ident,
}

impl ProjectionHygiene {
    pub(super) fn new(input: &DeriveInput, projection: &ProjectionDeclaration) -> Self {
        let mut used = collect_used_idents(input, projection);
        let mixed = Span::mixed_site();
        Self {
            schema_type: projection.schema.to_token_stream(),
            root_type: projection.root.to_token_stream(),
            q_ty: fresh_ident("__WorthProjQ", mixed, &mut used),
            b_ty: fresh_ident("__WorthProjB", mixed, &mut used),
            row_local: fresh_ident("__worth_proj_row", mixed, &mut used),
            related_local: fresh_ident("__worth_proj_related", mixed, &mut used),
        }
    }
}

fn collect_used_idents(
    input: &DeriveInput,
    projection: &ProjectionDeclaration,
) -> BTreeSet<String> {
    let mut used = BTreeSet::new();
    collect_stream_idents(input.ident.to_token_stream(), &mut used);
    collect_stream_idents(input.generics.to_token_stream(), &mut used);
    collect_stream_idents(projection.schema.to_token_stream(), &mut used);
    collect_stream_idents(projection.root.to_token_stream(), &mut used);
    if let Some(ns) = &projection.namespace {
        collect_stream_idents(ns.to_token_stream(), &mut used);
    }
    for slot in &projection.slots {
        collect_stream_idents(slot.member.to_token_stream(), &mut used);
        collect_stream_idents(slot.selector.to_token_stream(), &mut used);
        collect_stream_idents(slot.marker.to_token_stream(), &mut used);
        collect_stream_idents(slot.value.to_token_stream(), &mut used);
        match &slot.kind {
            SlotKind::Field { selection, .. } => {
                collect_stream_idents(selection.to_token_stream(), &mut used);
            }
            SlotKind::OneOf(one_of) => {
                collect_stream_idents(one_of.group.to_token_stream(), &mut used);
            }
            SlotKind::Relation(tr) => {
                collect_stream_idents(tr.relation.to_token_stream(), &mut used);
                collect_stream_idents(tr.child.to_token_stream(), &mut used);
                collect_stream_idents(tr.nested.to_token_stream(), &mut used);
                if let Some(rev) = &tr.reverse_from {
                    collect_stream_idents(rev.to_token_stream(), &mut used);
                }
            }
        }
    }
    for name in &projection.names {
        collect_stream_idents(name.member.to_token_stream(), &mut used);
        collect_stream_idents(name.value.to_token_stream(), &mut used);
    }
    used
}
