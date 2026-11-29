//! Fresh def-site (`mixed_site`) identifiers for `#[derive(WorthQuery)]`.
//!
//! Walks every interpolated caller token stream (normalizing `r#` raw
//! identifiers) before picking fresh names for generated locals, witnesses,
//! aliases, and helper functions so outer `const`s, unit structs, or `__worth_*`
//! names can never shadow or collide.
use super::grammar::{QueryDeclaration, QueryScope};
use super::predicates::PredicateRhs;
use crate::hygiene::{collect_stream_idents, fresh_ident};
use proc_macro2::Span;
use quote::ToTokens;
use std::collections::BTreeSet;
use syn::{DeriveInput, Ident};

pub(super) struct HygienicNames {
    pub(super) schema_alias: Ident,
    pub(super) result_alias: Ident,
    pub(super) root_alias: Ident,
    pub(super) bindings_alias: Ident,
    pub(super) index_alias: Ident,
    pub(super) params_local: Ident,
    pub(super) input_local: Ident,
    pub(super) value_local: Ident,
    pub(super) builder_local: Ident,
    pub(super) shape_local: Ident,
    pub(super) clauses_local: Ident,
    pub(super) related_local: Ident,
    pub(super) encode_lit_fn: Ident,
    pub(super) same_ty_trait: Ident,
    pub(super) lit_field_ty: Ident,
    pub(super) lit_val_ty: Ident,
    pub(super) lit_val_local: Ident,
    pub(super) lit_bind_local: Ident,
    pub(super) live_payload: Ident,
    pub(super) live_payload_key: Ident,
}

impl HygienicNames {
    pub(super) fn new(input: &DeriveInput, spec: &QueryDeclaration) -> Self {
        let mut used = collect_used_idents(input, spec);
        let mixed = Span::mixed_site();
        Self {
            schema_alias: fresh_ident("__WorthQuerySchema", mixed, &mut used),
            result_alias: fresh_ident("__WorthQueryResult", mixed, &mut used),
            root_alias: fresh_ident("__WorthQueryRoot", mixed, &mut used),
            bindings_alias: fresh_ident("__WorthQueryBindings", mixed, &mut used),
            index_alias: fresh_ident("__WorthQueryIndex", mixed, &mut used),
            params_local: fresh_ident("__worth_query_params", mixed, &mut used),
            input_local: fresh_ident("__worth_query_input", mixed, &mut used),
            value_local: fresh_ident("__worth_query_param_val", mixed, &mut used),
            builder_local: fresh_ident("__worth_query_builder", mixed, &mut used),
            shape_local: fresh_ident("__worth_query_shape", mixed, &mut used),
            clauses_local: fresh_ident("__worth_query_clauses", mixed, &mut used),
            related_local: fresh_ident("__worth_query_related", mixed, &mut used),
            encode_lit_fn: fresh_ident("__worth_query_encode_lit", mixed, &mut used),
            same_ty_trait: fresh_ident("__WorthQueryExactLitType", mixed, &mut used),
            lit_field_ty: fresh_ident("__WorthQueryLitField", mixed, &mut used),
            lit_val_ty: fresh_ident("__WorthQueryLitValue", mixed, &mut used),
            lit_val_local: fresh_ident("__worth_query_lit_value", mixed, &mut used),
            lit_bind_local: fresh_ident("__worth_query_lit_bind", mixed, &mut used),
            live_payload: fresh_ident("__worth_query_live_payload", mixed, &mut used),
            live_payload_key: fresh_ident("__worth_query_live_payload_key", mixed, &mut used),
        }
    }
}

fn collect_used_idents(input: &DeriveInput, spec: &QueryDeclaration) -> BTreeSet<String> {
    let mut used = BTreeSet::new();
    collect_stream_idents(input.ident.to_token_stream(), &mut used);
    collect_stream_idents(spec.schema.to_token_stream(), &mut used);
    collect_stream_idents(spec.context.to_token_stream(), &mut used);
    collect_stream_idents(spec.namespace.to_token_stream(), &mut used);
    collect_stream_idents(spec.query.to_token_stream(), &mut used);
    collect_stream_idents(spec.input.to_token_stream(), &mut used);
    collect_stream_idents(spec.binding.to_token_stream(), &mut used);
    collect_stream_idents(spec.result.to_token_stream(), &mut used);
    collect_stream_idents(spec.limits.to_token_stream(), &mut used);
    if let Some(p) = &spec.parameters_binding {
        collect_stream_idents(p.to_token_stream(), &mut used);
    }
    if let Some(p) = &spec.parameters_fn {
        collect_stream_idents(p.to_token_stream(), &mut used);
    }
    if let Some(b) = &spec.bindings {
        collect_stream_idents(b.to_token_stream(), &mut used);
    }
    if let Some(v) = &spec.validate {
        collect_stream_idents(v.to_token_stream(), &mut used);
    }
    match &spec.scope {
        QueryScope::Field {
            member,
            value_ty,
            selection,
            ..
        } => {
            collect_stream_idents(member.to_token_stream(), &mut used);
            collect_stream_idents(value_ty.to_token_stream(), &mut used);
            collect_stream_idents(selection.to_token_stream(), &mut used);
        }
        QueryScope::Principal { selection, .. } => {
            collect_stream_idents(selection.to_token_stream(), &mut used);
        }
        QueryScope::Value {
            selection,
            function,
            ..
        } => {
            collect_stream_idents(selection.to_token_stream(), &mut used);
            collect_stream_idents(function.to_token_stream(), &mut used);
        }
    }
    for param in &spec.params {
        collect_stream_idents(param.member.to_token_stream(), &mut used);
        collect_stream_idents(param.value_ty.to_token_stream(), &mut used);
        collect_stream_idents(param.selector.to_token_stream(), &mut used);
        if let Some(b) = &param.binding {
            collect_stream_idents(b.to_token_stream(), &mut used);
        }
    }
    if let Some(mi) = &spec.managed_index {
        collect_stream_idents(mi.index.to_token_stream(), &mut used);
    }
    if let Some(def) = &spec.definition {
        collect_stream_idents(def.root.to_token_stream(), &mut used);
        for expr in [
            def.cardinality.as_ref(),
            def.disclosure.as_ref(),
            def.basis_support.as_ref(),
            def.lanes.as_ref(),
            def.ability.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            collect_stream_idents(expr.to_token_stream(), &mut used);
        }
        for path in &def.root_paths {
            for hop in &path.hops {
                collect_stream_idents(hop.relation.to_token_stream(), &mut used);
            }
        }
        for pred in &def.predicates {
            collect_stream_idents(pred.field.to_token_stream(), &mut used);
            if let PredicateRhs::Literal(expr) = &pred.rhs {
                collect_stream_idents(expr.to_token_stream(), &mut used);
            }
        }
        for rel in &def.related_predicates {
            collect_stream_idents(rel.relation.to_token_stream(), &mut used);
            for pred in &rel.target_predicates {
                collect_stream_idents(pred.field.to_token_stream(), &mut used);
                if let PredicateRhs::Literal(expr) = &pred.rhs {
                    collect_stream_idents(expr.to_token_stream(), &mut used);
                }
            }
        }
        if let Some(super::predicates::LiveMode::Effect(live)) = &def.live {
            collect_stream_idents(live.effect.to_token_stream(), &mut used);
            collect_stream_idents(live.row_key.clone(), &mut used);
            collect_stream_idents(live.payload_key.clone(), &mut used);
        }
        for ord in &def.order_by {
            collect_stream_idents(ord.slot.to_token_stream(), &mut used);
        }
    }
    used
}
