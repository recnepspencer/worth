//! `memoize(capacity = N[, disclosure_scope_key = principal])`.
use crate::facade_paths::host;
use crate::grammar::Once;
use proc_macro2::TokenStream;
use quote::quote;
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;
use syn::{Expr, ExprLit, Lit, Path};

pub(super) struct Memoize {
    capacity: Expr,
    per_principal: bool,
}

impl Memoize {
    pub(super) fn parse(meta: &ParseNestedMeta<'_>) -> syn::Result<Self> {
        let mut capacity = Once::<Expr>::new("capacity");
        let mut disclosure = Once::<Path>::new("disclosure_scope_key");
        meta.parse_nested_meta(|meta| {
            if meta.path.is_ident("capacity") {
                capacity.set(&meta, crate::grammar::value(&meta)?)
            } else if meta.path.is_ident("disclosure_scope_key") {
                disclosure.set(&meta, crate::grammar::value(&meta)?)
            } else {
                Err(meta.error("expected `capacity = N` or `disclosure_scope_key = principal`"))
            }
        })?;
        let capacity = capacity.required(meta.path.span(), "WorthQueryReading")?;
        if let Expr::Lit(ExprLit {
            lit: Lit::Int(literal),
            ..
        }) = &capacity
            && literal.base10_parse::<u64>()? == 0
        {
            return Err(syn::Error::new_spanned(
                literal,
                "a memoized reading keeps at least one answer",
            ));
        }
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
            per_principal,
        })
    }

    pub(super) fn contract(&self) -> TokenStream {
        let host = host();
        let capacity = &self.capacity;
        let disclosed = self
            .per_principal
            .then(|| quote!(.disclosed_per_principal()));
        quote! {
            const MEMO: ::core::option::Option<#host::primary_graph::WorthQueryReadingMemo> =
                ::core::option::Option::Some(
                    #host::primary_graph::WorthQueryReadingMemo::capacity(#capacity) #disclosed
                );
        }
    }
}
