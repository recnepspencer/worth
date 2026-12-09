//! `#[derive(WorthNameRole)]` and `#[derive(WorthNameDiscriminator)]`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, Result};

use crate::attr::{refuse_on, Attrs};
use crate::binary::explicit_tag;
use crate::fields::persisted;

pub(crate) fn role(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let namespace = attrs.name("namespace", "acme.roles")?;
    attrs.finish("namespace")?;
    let Data::Enum(data) = &input.data else {
        return Err(Error::new(
            input.ident.span(),
            "naming roles are a fieldless enum with an explicit tag per role",
        ));
    };
    if data.variants.is_empty() {
        return Err(Error::new(input.ident.span(), "declare at least one role"));
    }
    let mut roles = Vec::new();
    let mut tags = Vec::new();
    let mut variants = Vec::new();
    for variant in &data.variants {
        refuse_on(&variant.attrs, "a name role's variant")?;
        if !matches!(variant.fields, Fields::Unit) {
            return Err(Error::new(
                variant.ident.span(),
                "a role carries no data; put sibling data in a WorthNameDiscriminator",
            ));
        }
        let tag = explicit_tag(variant, 16)?;
        let name = persisted(&variant.ident);
        roles.push(quote!((#tag, #name)));
        tags.push(tag);
        variants.push(variant.ident.clone());
    }
    let ident = &input.ident;
    Ok(quote! {
        impl #ident {
            /// This role's persisted tag, usable in constants.
            pub const fn role_tag(self) -> u16 {
                match self { #(Self::#variants => #tags,)* }
            }
        }
        impl ::worth_query_decl::WorthNameRole for #ident {
            const NAMESPACE: &'static str = #namespace;
            const ROLES: &'static [(u16, &'static str)] = &[#(#roles),*];
            fn tag(self) -> u16 {
                self.role_tag()
            }
            fn from_tag(tag: u16) -> ::core::option::Option<Self> {
                match tag {
                    #(#tags => ::core::option::Option::Some(Self::#variants),)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

/// The discriminator's binary codec and its role; it is a concrete type.
pub(crate) fn discriminator(input: DeriveInput) -> Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "a discriminator is a concrete type; remove the generic parameters",
        ));
    }
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let role = match attrs.take("role")? {
        Some(entry) => entry.path()?.clone(),
        None => {
            return Err(Error::new(
                attrs.span(),
                "a discriminator tells apart siblings of one role: add `role = RoleEnum`",
            ))
        }
    };
    let ident = input.ident.clone();
    let codec = crate::binary::emit(input, &mut attrs)?;
    attrs.finish("role, namespace, version")?;
    Ok(quote! {
        #codec
        impl ::worth_query_decl::WorthNameDiscriminator for #ident {
            type Role = #role;
        }
    })
}
