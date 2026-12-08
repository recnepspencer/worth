//! Fresh def-site (`mixed_site`) identifiers for `#[derive(WorthBinaryValue)]`.
use super::grammar::BinaryValueDeclaration;
use crate::hygiene::{collect_stream_idents, fresh_ident};
use proc_macro2::Span;
use quote::ToTokens;
use std::collections::BTreeSet;
use syn::{DeriveInput, Ident};

pub(super) struct HygienicNames {
    pub(super) field_locals: Vec<Ident>,
    pub(super) value_param: Ident,
    pub(super) writer_param: Ident,
    pub(super) admission_param: Ident,
    pub(super) raw_param: Ident,
    pub(super) reader_param: Ident,
    pub(super) tag_local: Ident,
    pub(super) decoded_local: Ident,
    pub(super) reason_param: Ident,
}

impl HygienicNames {
    pub(super) fn new(input: &DeriveInput, spec: &BinaryValueDeclaration) -> Self {
        let mut used = collect_used_idents(input, spec);
        let mixed = Span::mixed_site();
        let field_count = spec
            .cases
            .iter()
            .map(|case| case.fields.len())
            .max()
            .unwrap_or(0);
        let field_locals = (0..field_count)
            .map(|i| fresh_ident(&format!("__worth_binary_f{i}"), mixed, &mut used))
            .collect();
        Self {
            field_locals,
            value_param: fresh_ident("__worth_binary_value", mixed, &mut used),
            writer_param: fresh_ident("__worth_binary_writer", mixed, &mut used),
            admission_param: fresh_ident("__worth_binary_admission", mixed, &mut used),
            raw_param: fresh_ident("__worth_binary_raw", mixed, &mut used),
            reader_param: fresh_ident("__worth_binary_reader", mixed, &mut used),
            tag_local: fresh_ident("__worth_binary_tag", mixed, &mut used),
            decoded_local: fresh_ident("__worth_binary_decoded", mixed, &mut used),
            reason_param: fresh_ident("__worth_binary_reason", mixed, &mut used),
        }
    }
}

fn collect_used_idents(input: &DeriveInput, spec: &BinaryValueDeclaration) -> BTreeSet<String> {
    let mut used = BTreeSet::new();
    collect_stream_idents(input.ident.to_token_stream(), &mut used);
    collect_stream_idents(input.generics.to_token_stream(), &mut used);
    collect_stream_idents(spec.binding.to_token_stream(), &mut used);
    if let Some(validate) = &spec.validate {
        collect_stream_idents(validate.to_token_stream(), &mut used);
    }
    for case in &spec.cases {
        collect_stream_idents(case.variant.to_token_stream(), &mut used);
        for field in &case.fields {
            collect_stream_idents(field.ident.to_token_stream(), &mut used);
        }
    }
    for ty in spec.field_types() {
        collect_stream_idents(ty.to_token_stream(), &mut used);
    }
    used
}
