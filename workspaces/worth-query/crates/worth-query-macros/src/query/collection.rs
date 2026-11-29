//! Collection clauses choose named folds on the installed query request.
use crate::grammar::{unknown_key, value, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{meta::ParseNestedMeta, DeriveInput, Expr, Type};

use super::grammar::QueryDeclaration;

pub(super) struct CollectionFold {
    summary: Type,
    identity: Expr,
    fold: Expr,
    grouping: Option<(Type, Expr)>,
}

impl CollectionFold {
    pub(super) fn parse(meta: &ParseNestedMeta<'_>, rollup: bool) -> syn::Result<Self> {
        let mut summary = Once::new("summary");
        let mut identity = Once::new("identity");
        let mut fold = Once::new("fold");
        let mut key = Once::new("key");
        let mut group_by = Once::new("group_by");
        let keys = if rollup {
            &["summary", "identity", "fold", "key", "group_by"][..]
        } else {
            &["summary", "identity", "fold"][..]
        };
        meta.parse_nested_meta(|entry| {
            match entry.path.get_ident().map(ToString::to_string).as_deref() {
                Some("summary") => summary.set(&entry, value(&entry)?),
                Some("identity") => identity.set(&entry, value(&entry)?),
                Some("fold") => fold.set(&entry, value(&entry)?),
                Some("key") if rollup => key.set(&entry, value(&entry)?),
                Some("group_by") if rollup => group_by.set(&entry, value(&entry)?),
                _ => Err(unknown_key(&entry, super::DERIVE, keys)),
            }
        })?;
        let span = syn::spanned::Spanned::span(&meta.path);
        let grouping = if rollup {
            Some((
                key.required(span, super::DERIVE)?,
                group_by.required(span, super::DERIVE)?,
            ))
        } else {
            None
        };
        Ok(Self {
            summary: summary.required(span, super::DERIVE)?,
            identity: identity.required(span, super::DERIVE)?,
            fold: fold.required(span, super::DERIVE)?,
            grouping,
        })
    }
}

pub(super) fn emit(input: &DeriveInput, spec: &QueryDeclaration) -> TokenStream {
    if spec.summary.is_none() && spec.rollup.is_none() {
        return TokenStream::new();
    }
    let header = crate::grammar::Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (vis, intent, schema) = (header.visibility, header.ident, &spec.schema);
    let host = crate::facade_paths::host();
    let entry = quote!(#host::application_entry);
    let denial = quote!(#entry::WorthQueryCollectionShapingDenial);
    let methods = spec.summary.iter().chain(&spec.rollup).map(|clause| {
        let CollectionFold { summary, identity, fold, grouping } = clause;
        let request = quote!(&#entry::WorthQueryApplicationRequest<'_, '_, '_, #schema>);
        match grouping {
            None => quote! {
                #vis fn summarize(self, request: #request)
                    -> ::core::result::Result<#summary, #denial>
                {
                    request.query(self).query_summary(#identity, #fold)
                }
            },
            Some((key, group_by)) => quote! {
                #vis fn rollup(self, request: #request)
                    -> ::core::result::Result<impl ::core::convert::AsRef<[(#key, #summary)]>, #denial>
                {
                    request.query(self).query_rollup(#identity, #group_by, #fold)
                }
            },
        }
    });
    quote! {
        impl #parameters #intent #arguments #constraints {
            #(#methods)*
        }
    }
}
