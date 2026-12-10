//! `#[derive(WorthAbilities)]`: a fieldless enum of domain abilities, one
//! explicit `Ability::Custom` slot per variant, and the ability expressions
//! other derives accept (`ability = Read`, `deny_on(Approve, Acme::Publish)`).

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, Ident, Path, Result};

use crate::attr::{is_persisted_name, refuse_on, Attrs};
use crate::binary::explicit_tag;
use crate::fields::persisted;

/// `Ability::CAPACITY`: one bit of a rights mask per domain ability.
const CAPACITY: u16 = 64;

const BUILTIN: [&str; 11] = [
    "Read",
    "ReadSensitive",
    "Reveal",
    "Write",
    "Merge",
    "Approve",
    "Enter",
    "Commit",
    "Fork",
    "Protect",
    "BreakGlass",
];

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let namespace = attrs.name("abilities", "acme.abilities")?;
    attrs.finish("abilities")?;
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
    let Data::Enum(data) = &input.data else {
        return Err(Error::new(
            input.ident.span(),
            "domain abilities are a fieldless enum with an explicit slot per ability",
        ));
    };
    if data.variants.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "declare at least one ability",
        ));
    }
    if data.variants.len() > usize::from(CAPACITY) {
        return Err(Error::new(
            input.ident.span(),
            format!(
                "{} domain abilities declared; a program has at most {CAPACITY} (one bit of a rights mask each)",
                data.variants.len()
            ),
        ));
    }
    let mut slots = BTreeMap::new();
    let mut names = BTreeSet::new();
    let (mut pairs, mut tags, mut variants) = (Vec::new(), Vec::new(), Vec::new());
    for variant in &data.variants {
        refuse_on(&variant.attrs, "an ability's variant")?;
        if !matches!(variant.fields, Fields::Unit) {
            return Err(Error::new(
                variant.ident.span(),
                "an ability carries no data",
            ));
        }
        let tag = explicit_tag(variant, 8)?;
        if tag >= CAPACITY {
            return Err(Error::new(
                variant.ident.span(),
                format!(
                    "ability slot {tag} is out of range; slots are 0 to {}",
                    CAPACITY - 1
                ),
            ));
        }
        if let Some(first) = slots.insert(tag, variant.ident.to_string()) {
            return Err(Error::new(
                variant.ident.span(),
                format!("`{}` reuses slot {tag} of `{first}`; two abilities sharing a slot share every grant", variant.ident),
            ));
        }
        let name = snake(&persisted(&variant.ident));
        if !is_persisted_name(&name) {
            return Err(Error::new(
                variant.ident.span(),
                format!("`{name}` is not a persisted ability name; name the variant in CamelCase, such as `ReadSymbol`"),
            ));
        }
        if !names.insert(name.clone()) {
            return Err(Error::new(
                variant.ident.span(),
                format!("`{}` persists as `{name}`, like an earlier variant; every ability has its own name", variant.ident),
            ));
        }
        let tag = u32::from(tag);
        pairs.push(quote!((::worth_query_decl::custom_slot::<#tag>(), #name)));
        tags.push(tag);
        variants.push(variant.ident.clone());
    }
    let ident = &input.ident;
    Ok(quote! {
        impl #ident {
            /// This ability as an [`Ability::Custom`] slot, usable in constants.
            pub const fn ability(self) -> ::worth_query_decl::Ability {
                match self {
                    #(Self::#variants => ::worth_query_decl::Ability::Custom(::worth_query_decl::custom_slot::<#tags>()),)*
                }
            }
        }
        impl ::worth_query_decl::WorthAbilities for #ident {
            const ABILITIES: ::worth_query_decl::AbilitySetDecl =
                ::worth_query_decl::AbilitySetDecl::new(#namespace, &[#(#pairs),*]);
            const ALL: &'static [Self] = &[#(Self::#variants),*];
            fn slot(self) -> ::worth_query_decl::AbilityId {
                match self {
                    #(Self::#variants => ::worth_query_decl::custom_slot::<#tags>(),)*
                }
            }
            fn from_slot(slot: ::worth_query_decl::AbilityId) -> ::core::option::Option<Self> {
                match slot.get() {
                    #(#tags => ::core::option::Option::Some(Self::#variants),)*
                    _ => ::core::option::Option::None,
                }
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

/// One ability as a constant expression: a built-in word (`Read`,
/// `Ability::Read`) or a `WorthAbilities` variant (`Acme::Publish`).
pub(crate) fn ability(path: &Path) -> Result<TokenStream> {
    let segments: Vec<&Ident> = path.segments.iter().map(|s| &s.ident).collect();
    let builtin = match segments.as_slice() {
        [word] => Some(*word),
        [qualifier, word] if *qualifier == "Ability" => Some(*word),
        _ => None,
    };
    match builtin {
        Some(word) if BUILTIN.iter().any(|builtin| word == builtin) => {
            Ok(quote!(::worth_query_decl::Ability::#word))
        }
        Some(word) => Err(Error::new_spanned(
            path,
            format!("`{word}` is not an ability: use a built-in one ({}) or a #[derive(WorthAbilities)] variant such as `AcmeAbility::Publish`", BUILTIN.join(", ")),
        )),
        None => Ok(quote!((#path).ability())),
    }
}

/// The rights holding `paths`, as a constant expression.
pub(crate) fn rights(paths: &[Path]) -> Result<TokenStream> {
    let abilities = paths.iter().map(ability).collect::<Result<Vec<_>>>()?;
    Ok(quote!(::worth_query_decl::Rights::NONE #(.with(#abilities))*))
}
