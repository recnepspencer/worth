//! Extends the recurring fire's operation access with the hook's domain access.
use super::RecurringRule;
use crate::grammar::field_selector::FieldSelector;
use proc_macro2::TokenStream;
use quote::{quote, ToTokens};
use syn::meta::ParseNestedMeta;
use syn::punctuated::Punctuated;
use syn::{bracketed, parenthesized, Expr, Ident, Token, Type};

const READS: &[&str] = &[
    "rule_id",
    "revision",
    "due_ns",
    "interval_ns",
    "max_fires",
    "fired_count",
    "lifecycle",
];
const WRITES: &[&str] = &["revision", "due_ns", "fired_count", "lifecycle"];

#[derive(Default)]
pub(super) struct Access {
    clauses: Vec<(Ident, Vec<TokenStream>)>,
}

impl Access {
    pub(super) fn parse(meta: &ParseNestedMeta<'_>) -> syn::Result<Self> {
        let content;
        parenthesized!(content in meta.input);
        let mut access = Self::default();
        while !content.is_empty() {
            let kind: Ident = content.parse()?;
            content.parse::<Token![:]>()?;
            let members;
            bracketed!(members in content);
            let values = match kind.to_string().as_str() {
                "read_fields" | "writes" => {
                    Punctuated::<Expr, Token![,]>::parse_terminated(&members)?
                        .into_iter()
                        .map(ToTokens::into_token_stream)
                        .collect()
                }
                "read_entities"
                | "read_relations"
                | "read_derived_relations"
                | "reads_records"
                | "writes_records"
                | "creates"
                | "deletes"
                | "links"
                | "unlinks" => Punctuated::<Type, Token![,]>::parse_terminated(&members)?
                    .into_iter()
                    .map(ToTokens::into_token_stream)
                    .collect(),
                _ => {
                    return Err(syn::Error::new_spanned(
                        kind,
                        "unsupported recurring fire access clause",
                    ))
                }
            };
            content.parse::<Token![;]>()?;
            access.extend(kind, values);
        }
        Ok(access)
    }

    fn extend(&mut self, kind: Ident, values: Vec<TokenStream>) {
        if let Some((_, existing)) = self.clauses.iter_mut().find(|(key, _)| *key == kind) {
            existing.extend(values);
        } else {
            self.clauses.push((kind, values));
        }
    }

    pub(super) fn emit(&self, rule: &RecurringRule) -> syn::Result<(TokenStream, Vec<Type>)> {
        let mut access = Self {
            clauses: self.clauses.clone(),
        };
        for (kind, fields) in [
            (syn::parse_quote!(read_fields), READS),
            (syn::parse_quote!(writes), WRITES),
        ] {
            access.extend(
                kind,
                fields.iter().map(|field| rule.column(field)).collect(),
            );
        }
        let mut tokens = TokenStream::new();
        let mut markers = Vec::new();
        for (kind, values) in access.clauses {
            let mut seen = std::collections::BTreeSet::new();
            let values: Vec<_> = values
                .into_iter()
                .filter(|value| seen.insert(value.to_string()))
                .collect();
            if kind == "writes" {
                for value in &values {
                    match syn::parse2(value.clone())? {
                        FieldSelector::Nominal { write_marker, .. } => markers.push(write_marker),
                        FieldSelector::Selection(_) => {
                            return Err(syn::Error::new_spanned(
                                value,
                                "expected a record column such as Row::COL.field",
                            ))
                        }
                    }
                }
            }
            tokens.extend(quote!(#kind: [#(#values),*];));
        }
        Ok((tokens, markers))
    }
}
