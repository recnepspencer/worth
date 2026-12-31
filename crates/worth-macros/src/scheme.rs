//! Entity names, their roles and their split discriminators.

use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::attr::Attrs;
use crate::fields::{named_fields, persisted};

const KEYS: &str = "name, version, entity, role, split(..)";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !named_fields(&input, "naming scheme")?.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "a naming scheme is a unit struct; its names belong to the rows it names",
        ));
    }
    let name = attrs.name("acme.parts")?;
    let version = attrs.version()?;
    let target = attrs
        .take("entity")?
        .ok_or_else(|| Error::new(attrs.span(), "a naming scheme requires entity = E"))?
        .path()?
        .clone();
    let role =
        match attrs.take("role")? {
            Some(entry) => entry.path()?.clone(),
            None => return Err(Error::new(
                attrs.span(),
                "a scheme names its roles: add `role = RoleEnum` (a #[derive(WorthNameRole)] enum)",
            )),
        };
    let mut decl = quote! {
        ::worth_query_decl::lowering::NamingSchemeDecl::new::<#role>(#name, #version, <#target as ::worth_query_decl::lowering::WorthRow>::ROW_NAME)
    };
    let mut checks = Vec::new();
    let mut associations = Vec::new();
    let mut types = BTreeSet::new();
    let ident = &input.ident;
    if let Some(entry) = attrs.take("split")? {
        let rules = entry.list("split(Role = Discriminator, ...)")?;
        let mut seen = BTreeSet::new();
        let mut splits = Vec::new();
        for rule in rules {
            let variant = rule.path.get_ident().ok_or_else(|| {
                Error::new(
                    rule.span(),
                    "a split rule starts with one role variant: `Edge = Ordinal`",
                )
            })?;
            if !seen.insert(persisted(variant)) {
                return Err(Error::new(
                    rule.span(),
                    format!("duplicate split discriminator for role `{variant}`; siblings of one role are told apart one way"),
                ));
            }
            let discriminator = rule.path()?;
            splits.push(quote! {
                ::worth_query_decl::lowering::SplitRule::new(
                    <#role>::#variant.role_tag(),
                    <#discriminator as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT,
                )
            });
            if types.insert(quote!(#discriminator).to_string()) {
                associations.push(
                    quote!(impl ::worth_query_decl::lowering::SplitsWith<#discriminator> for #ident {}),
                );
                checks.push(quote!(splits::<#discriminator>();));
            }
        }
        decl.extend(quote!(.splits(&[#(#splits),*])));
    }
    attrs.finish(KEYS)?;
    let checks = (!checks.is_empty()).then(|| {
        quote! {
            const _: fn() = || {
                fn splits<D: ::worth_query_decl::lowering::WorthNameDiscriminator<Role = #role>>() {}
                #(#checks)*
            };
        }
    });
    Ok(quote! {
        impl ::worth_query_decl::lowering::WorthNamingScheme for #ident {
            type Target = #target;
            type Role = #role;
            const SCHEME: ::worth_query_decl::lowering::NamingSchemeDecl = #decl;
        }
        #checks
        #(#associations)*
    })
}

pub(crate) fn gate(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    if !named_fields(&input, "reference gate")?.is_empty() {
        return Err(Error::new(
            ident.span(),
            "a reference gate is a unit struct",
        ));
    }
    let name = attrs.name("release.references")?;
    attrs.finish("name")?;
    Ok(quote! {
        impl ::worth_query_decl::lowering::WorthReferenceGate for #ident {
            const NAME: &'static str = #name;
        }
        impl ::worth_query_decl::lowering::PolicyGate for #ident {
            const GATE: ::worth_query_decl::lowering::BranchGateDecl =
                ::worth_query_decl::lowering::BranchGateDecl::reference::<Self>();
        }
    })
}
