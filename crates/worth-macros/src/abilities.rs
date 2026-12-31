//! `#[derive(WorthAbilities)]`: a plain fieldless enum of domain abilities.
//! Each variant's identity is its namespace and persisted name
//! (`AbilityId::named`), so there is no number to pick: reordering or adding
//! variants never moves a persisted grant.

use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, Result};

use crate::attr::{refuse_on, Attrs};
use crate::fields::persisted;
use worth_id::is_persisted_name;

/// `Rights::DOMAIN_CAPACITY`: the domain abilities one program holds.
const CAPACITY: usize = 256;

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let namespace = attrs.name("acme.abilities")?;
    attrs.finish("name")?;
    if !is_persisted_name(&namespace) {
        return Err(Error::new(
            input.ident.span(),
            format!("`{namespace}` is not a persisted name; use a lowercase dotted namespace such as `acme.abilities`"),
        ));
    }
    if persisted(&input.ident) == "Ability" {
        return Err(Error::new(
            input.ident.span(),
            "rename this enum: `Ability::Read` always names the built-in ability, so a domain enum called `Ability` would be silently read as built-in rights",
        ));
    }
    if !input.generics.params.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "domain abilities are a concrete enum; remove the generic parameters",
        ));
    }
    if let Some(repr) = input.attrs.iter().find(|attr| attr.path().is_ident("repr")) {
        return Err(Error::new_spanned(
            repr,
            "remove `#[repr(..)]`: an ability's identity is its namespace and name, never a number",
        ));
    }
    let Data::Enum(data) = &input.data else {
        return Err(Error::new(
            input.ident.span(),
            "domain abilities are a fieldless enum, one variant per ability",
        ));
    };
    if data.variants.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "declare at least one ability",
        ));
    }
    if data.variants.len() > CAPACITY {
        return Err(Error::new(
            input.ident.span(),
            format!(
                "{} domain abilities declared; a program holds at most {CAPACITY}",
                data.variants.len()
            ),
        ));
    }
    let mut seen = BTreeSet::new();
    let (mut names, mut variants) = (Vec::new(), Vec::new());
    for variant in &data.variants {
        refuse_on(&variant.attrs, "an ability's variant")?;
        if !matches!(variant.fields, Fields::Unit) {
            return Err(Error::new(
                variant.ident.span(),
                "an ability carries no data",
            ));
        }
        if let Some((_, discriminant)) = &variant.discriminant {
            return Err(Error::new_spanned(
                discriminant,
                format!(
                    "remove `= ..` from `{}`: an ability's identity is its namespace and name, so it has no number to pick or keep stable",
                    variant.ident
                ),
            ));
        }
        let name = snake(&persisted(&variant.ident));
        if !is_persisted_name(&name) {
            return Err(Error::new(
                variant.ident.span(),
                format!("`{name}` is not a persisted ability name; name the variant in CamelCase, such as `ReadSymbol`"),
            ));
        }
        if !seen.insert(name.clone()) {
            return Err(Error::new(
                variant.ident.span(),
                format!("`{}` persists as `{name}`, like an earlier variant; every ability has its own name", variant.ident),
            ));
        }
        names.push(name);
        variants.push(variant.ident.clone());
    }
    let ident = &input.ident;
    Ok(quote! {
        impl #ident {
            /// This ability as an [`Ability::Custom`], usable in constants.
            pub const fn ability(self) -> ::worth_query_decl::Ability {
                ::worth_query_decl::Ability::Custom(self.id())
            }
            /// This ability's identity, its namespace and persisted name,
            /// usable in constants.
            pub const fn id(self) -> ::worth_query_decl::lowering::AbilityId {
                match self {
                    #(Self::#variants => const { ::worth_query_decl::lowering::AbilityId::named(#namespace, #names) },)*
                }
            }
        }
        impl ::worth_query_decl::lowering::WorthAbilities for #ident {
            const ABILITIES: ::worth_query_decl::lowering::AbilitySetDecl =
                ::worth_query_decl::lowering::AbilitySetDecl::new(#namespace, &[#(#names),*]);
            const ALL: &'static [Self] = &[#(Self::#variants),*];
            fn id(self) -> ::worth_query_decl::lowering::AbilityId {
                #ident::id(self)
            }
        }
        impl ::core::convert::From<#ident> for ::worth_query_decl::Ability {
            fn from(ability: #ident) -> Self {
                ability.ability()
            }
        }
    })
}

/// The persisted name of `ReadSymbol`: `read_symbol`.
fn snake(ident: &str) -> String {
    let mut out = String::new();
    for (index, c) in ident.chars().enumerate() {
        if c.is_ascii_uppercase() && index > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}
