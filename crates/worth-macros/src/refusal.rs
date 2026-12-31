//! Reuse the ordinary enum codec, assigning declaration-order tags when
//! the author supplies none. Presentation never enters the fingerprint.
use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::{parse_quote, Data, DeriveInput, Error, Fields, Ident, Result};

use crate::{attr::Attrs, binary, fields::persisted};

pub(crate) fn derive(mut input: DeriveInput) -> Result<TokenStream> {
    let name = input.ident.clone();
    let mut attrs = Attrs::parse(&input.attrs, name.span())?;
    let namespace = attrs.name("acme.refusal")?;
    if namespace.trim().is_empty() {
        return Err(Error::new(
            name.span(),
            "a refusal needs a nonempty namespace",
        ));
    }
    let version = attrs.version()?;
    let structural = attrs.flag("structural")?;
    attrs.finish("name, version, structural")?;
    let Data::Enum(data) = &mut input.data else {
        return Err(Error::new(name.span(), "a ProducerRefusal is an enum"));
    };
    if !input.generics.params.is_empty() {
        return Err(Error::new(
            name.span(),
            "a ProducerRefusal needs concrete evidence types",
        ));
    }
    let implicit = data.variants.iter().all(|v| v.discriminant.is_none());
    if implicit && !input.attrs.iter().any(|a| a.path().is_ident("repr")) {
        input.attrs.push(parse_quote!(#[repr(u16)]));
    }
    let mut arms = TokenStream::new();
    let formatter = Ident::new("__formatter", Span::mixed_site());
    for (index, variant) in data.variants.iter_mut().enumerate() {
        let ident = &variant.ident;
        let mut attrs = Attrs::parse(&variant.attrs, ident.span())?;
        let message = attrs.required("say", "each refusal variant")?.str()?;
        if message.trim().is_empty() {
            return Err(Error::new(
                ident.span(),
                "give this refusal a nonempty message",
            ));
        }
        attrs.finish("say")?;
        variant.attrs.retain(|a| !a.path().is_ident("worth"));
        if implicit {
            variant.discriminant = Some((Default::default(), parse_quote!(#index)));
        }
        if let Fields::Unnamed(_) = &variant.fields {
            return Err(Error::new(
                ident.span(),
                "name refusal fields for {field} interpolation",
            ));
        }
        // Rust format strings can capture surrounding constants and even
        // recurse through {self}. Only capture this variant's evidence.
        let mut used = Vec::new();
        for placeholder in message.replace("{{", "").split('{').skip(1) {
            let field = placeholder
                .split_once('}')
                .and_then(|(key, _)| {
                    variant
                        .fields
                        .iter()
                        .filter_map(|f| f.ident.as_ref())
                        .find(|field| persisted(field) == key)
                })
                .ok_or_else(|| {
                    Error::new(
                        ident.span(),
                        "use {field} to name evidence declared on this refusal variant",
                    )
                })?;
            if !used.contains(&field) {
                used.push(field);
            }
        }
        arms.extend(quote! {
            Self::#ident { #(#used,)* .. } => ::core::write!(#formatter, #message),
        });
    }
    let codec = binary::emit_named(input, namespace, version, structural)?;
    Ok(quote! {
        #codec
        const _: () = ::core::assert!(
            <#name as ::worth_query_decl::__macro::__DerivedFieldMarker>::REFUSAL_EVIDENCE &&
            ::core::matches!(<#name as ::worth_query_decl::__macro::__DerivedFieldMarker>::CONTENT.references,
                ::worth_query_decl::lowering::References::None),
            "refusal evidence must be bounded and reference-free; secrets and unknown codecs are forbidden"
        );
        impl ::core::fmt::Display for #name {
            fn fmt(&self, #formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                match self { #arms }
            }
        }
        impl ::worth_query_decl::lowering::ProducerRefusal for #name {}
    })
}
