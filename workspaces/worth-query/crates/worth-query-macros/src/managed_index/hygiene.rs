//! Fresh def-site (`mixed_site`) identifiers for `#[derive(WorthManagedIndex)]`.
use super::grammar::{ManagedIndexDeclaration, ProbeSpec};
use crate::hygiene::{collect_stream_idents, fresh_ident};
use proc_macro2::Span;
use quote::ToTokens;
use std::collections::BTreeSet;
use syn::{DeriveInput, Ident};

pub(super) struct HygienicNames {
    pub(super) setup_param: Ident,
}

impl HygienicNames {
    pub(super) fn new(input: &DeriveInput, spec: &ManagedIndexDeclaration) -> Self {
        let mut used = collect_used_idents(input, spec);
        let mixed = Span::mixed_site();
        Self {
            setup_param: fresh_ident("__worth_managed_index_setup", mixed, &mut used),
        }
    }
}

fn collect_used_idents(input: &DeriveInput, spec: &ManagedIndexDeclaration) -> BTreeSet<String> {
    let mut used = BTreeSet::new();
    collect_stream_idents(input.ident.to_token_stream(), &mut used);
    collect_stream_idents(input.generics.to_token_stream(), &mut used);
    collect_stream_idents(spec.schema.to_token_stream(), &mut used);
    collect_stream_idents(spec.entity.to_token_stream(), &mut used);
    collect_stream_idents(spec.source.to_token_stream(), &mut used);
    match &spec.probe {
        ProbeSpec::ValueType(ty) | ProbeSpec::BindingType(ty) => {
            collect_stream_idents(ty.to_token_stream(), &mut used);
        }
    }
    for expr in [
        spec.source_scope.as_ref(),
        spec.structure.as_ref(),
        spec.membership.as_ref(),
        spec.maintenance.as_ref(),
        spec.refinement.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        collect_stream_idents(expr.to_token_stream(), &mut used);
    }
    if let Some(summary) = &spec.summary {
        collect_stream_idents(summary.to_token_stream(), &mut used);
    }
    if let Some(kind) = &spec.kind {
        for expr in kind.exprs() {
            collect_stream_idents(expr.to_token_stream(), &mut used);
        }
    }
    used
}
