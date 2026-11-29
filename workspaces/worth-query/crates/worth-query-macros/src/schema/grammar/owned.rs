//! `owned(key = .., cascade_delete = ..)` and the laws it decides.
use super::Owned;
use crate::grammar::Once;
use syn::meta::ParseNestedMeta;
use syn::{Expr, Ident, LitBool, Token};

const EXPECTED: &str = "expected `owned(key = Row::COL.key, cascade_delete = true | false)`";

pub(super) fn parse(meta: &ParseNestedMeta<'_>) -> syn::Result<Owned> {
    let content;
    syn::parenthesized!(content in meta.input);
    let (mut key, mut cascade_delete) = (None::<Expr>, None::<LitBool>);
    while !content.is_empty() {
        let name: Ident = content.parse()?;
        content.parse::<Token![=]>()?;
        let repeated = if name == "key" {
            key.replace(content.parse()?).is_some()
        } else if name == "cascade_delete" {
            cascade_delete.replace(content.parse()?).is_some()
        } else {
            return Err(syn::Error::new(name.span(), EXPECTED));
        };
        if repeated {
            return Err(syn::Error::new(
                name.span(),
                format!("duplicate `{name}` in `owned(..)`"),
            ));
        }
        if !content.is_empty() {
            content.parse::<Token![,]>()?;
        }
    }
    match (key, cascade_delete) {
        (Some(key), Some(cascade_delete)) => Ok(Owned {
            key,
            cascade_delete,
        }),
        _ => Err(meta.error(EXPECTED)),
    }
}

/// Ownership decides its relation's deletion law and needs the cardinality
/// it constrains to be written beside it.
pub(super) fn coherent(
    owned: &Once<Owned>,
    cardinality: &Once<Expr>,
    deletion: &Once<Expr>,
) -> syn::Result<()> {
    let Some(span) = owned.span() else {
        return Ok(());
    };
    if !cardinality.is_set() {
        return Err(syn::Error::new(
            span,
            "`owned(..)` requires `cardinality = \
             ApplicationRelationCardinality::exactly_one_target()`",
        ));
    }
    if let Some(deletion) = deletion.span() {
        return Err(syn::Error::new(
            deletion,
            "`owned(..)` decides the deletion law; remove `deletion`",
        ));
    }
    Ok(())
}
