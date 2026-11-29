//! Stable case identifiers are independent of Rust discriminants.
use crate::facade_paths::declaration;
use crate::grammar::{enum_variants, unknown_key, value, visit_keys, wire_name, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use std::collections::BTreeSet;
use syn::{DeriveInput, Fields, LitStr};

const DERIVE: &str = "WorthQueryFiniteCase";

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    visit_keys(&input.attrs, |_, meta| {
        Err(meta.error("put case names on variants"))
    })?;
    let mut written = BTreeSet::new();
    let mut cases = Vec::new();
    for variant in enum_variants(input, DERIVE, "a finite case")? {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new_spanned(
                variant,
                "finite cases are unit variants",
            ));
        }
        let mut rename = Once::<LitStr>::new("rename");
        visit_keys(&variant.attrs, |key, meta| match key {
            "rename" => rename.set(meta, value(meta)?),
            _ => Err(unknown_key(meta, DERIVE, &["rename"])),
        })?;
        let name = wire_name(rename.optional(), &variant.ident, "finite case")?;
        if !written.insert(name.value()) {
            return Err(syn::Error::new_spanned(
                name,
                "duplicate finite case identifier",
            ));
        }
        cases.push((variant.ident.clone(), name));
    }
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let name = header.ident;
    let (variants, names): (Vec<_>, Vec<_>) = cases.into_iter().unzip();
    let decl = declaration();
    Ok(quote! {
        impl #parameters #decl::application_schema::FiniteCase for #name #arguments #constraints {
            const CASES: &'static [Self] = &[#(Self::#variants),*];

            fn identifier(self) -> &'static str {
                match self { #(Self::#variants => #names,)* }
            }
            fn from_identifier(identifier: &str) -> ::core::option::Option<Self> {
                match identifier {
                    #(#names => ::core::option::Option::Some(Self::#variants),)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}
