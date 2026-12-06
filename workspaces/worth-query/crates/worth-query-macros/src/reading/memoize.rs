//! `memoize(capacity = N, bytes = B[, disclosure_scope_key = principal])`.
use crate::facade_paths::host;
use crate::grammar::Once;
use proc_macro2::TokenStream;
use quote::quote;
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;
use syn::{Expr, ExprLit, Lit, Path};

pub(super) struct Memoize {
    capacity: Expr,
    bytes: Expr,
    per_principal: bool,
}

impl Memoize {
    pub(super) fn parse(meta: &ParseNestedMeta<'_>) -> syn::Result<Self> {
        let mut capacity = Once::<Expr>::new("capacity");
        let mut bytes = Once::<Expr>::new("bytes");
        let mut disclosure = Once::<Path>::new("disclosure_scope_key");
        meta.parse_nested_meta(|meta| {
            if meta.path.is_ident("capacity") {
                capacity.set(&meta, crate::grammar::value(&meta)?)
            } else if meta.path.is_ident("bytes") {
                bytes.set(&meta, crate::grammar::value(&meta)?)
            } else if meta.path.is_ident("disclosure_scope_key") {
                disclosure.set(&meta, crate::grammar::value(&meta)?)
            } else {
                Err(meta.error(
                    "expected `capacity = N`, `bytes = B`, or `disclosure_scope_key = principal`",
                ))
            }
        })?;
        let capacity = capacity.required(meta.path.span(), "WorthQueryReading")?;
        let bytes = bytes.required(meta.path.span(), "WorthQueryReading")?;
        positive_limit(&capacity)?;
        positive_limit(&bytes)?;
        let per_principal =
            match disclosure.optional() {
                None => false,
                Some(key) if key.is_ident("principal") => true,
                Some(key) => return Err(syn::Error::new_spanned(
                    key,
                    "`principal` is the finite disclosure scope a reading can key its answers by",
                )),
            };
        Ok(Self {
            capacity,
            bytes,
            per_principal,
        })
    }

    pub(super) fn contract(&self, schema: &syn::Type) -> TokenStream {
        let host = host();
        let capacity = &self.capacity;
        let bytes = &self.bytes;
        let disclosed = self
            .per_principal
            .then(|| quote!(.disclosed_per_principal()));
        quote! {
            const MEMO: ::core::option::Option<#host::primary_graph::WorthQueryReadingMemo> =
                ::core::option::Option::Some(
                    #host::primary_graph::WorthQueryReadingMemo::bounded(#capacity, #bytes) #disclosed
                );

            fn memo_footprint(
                value: &<Self as #host::primary_graph::WorthQueryReading<#schema>>::Value,
            ) -> ::core::option::Option<usize> {
                ::core::option::Option::Some(
                    #host::primary_graph::MemoFootprint::owned_retained_bytes(value),
                )
            }
        }
    }

    pub(super) fn require_principal_scope(&self, span: proc_macro2::Span) -> syn::Result<()> {
        if self.per_principal {
            Ok(())
        } else {
            Err(syn::Error::new(
                span,
                "a governed reading memo requires `disclosure_scope_key = principal`",
            ))
        }
    }
}

fn positive_limit(limit: &Expr) -> syn::Result<()> {
    if let Expr::Lit(ExprLit {
        lit: Lit::Int(literal),
        ..
    }) = limit
        && literal.base10_parse::<u64>()? == 0
    {
        return Err(syn::Error::new_spanned(
            literal,
            "a reading memo requires positive limits",
        ));
    }
    Ok(())
}
