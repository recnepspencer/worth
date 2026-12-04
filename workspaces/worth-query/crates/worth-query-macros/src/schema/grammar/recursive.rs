//! `recursive(index = "..", max_depth = .., max_pairs = ..)`: a maintained
//! reachability closure over a self relation.
use super::Recursive;
use syn::meta::ParseNestedMeta;
use syn::{Expr, Ident, LitStr, Token};

const EXPECTED: &str =
    "expected `recursive(index = \"name\", max_depth = <hops>, max_pairs = <pairs>)`";

pub(super) fn parse(meta: &ParseNestedMeta<'_>) -> syn::Result<Recursive> {
    let content;
    syn::parenthesized!(content in meta.input);
    let (mut index, mut max_depth, mut max_pairs) = (None::<LitStr>, None::<Expr>, None::<Expr>);
    while !content.is_empty() {
        let name: Ident = content.parse()?;
        content.parse::<Token![=]>()?;
        let repeated = if name == "index" {
            index.replace(content.parse()?).is_some()
        } else if name == "max_depth" {
            max_depth.replace(content.parse()?).is_some()
        } else if name == "max_pairs" {
            max_pairs.replace(content.parse()?).is_some()
        } else {
            return Err(syn::Error::new(name.span(), EXPECTED));
        };
        if repeated {
            return Err(syn::Error::new(
                name.span(),
                format!("duplicate `{name}` in `recursive(..)`"),
            ));
        }
        if !content.is_empty() {
            content.parse::<Token![,]>()?;
        }
    }
    match (index, max_depth, max_pairs) {
        (Some(index), Some(max_depth), Some(max_pairs)) => Ok(Recursive {
            index,
            max_depth,
            max_pairs,
        }),
        _ => Err(meta.error(EXPECTED)),
    }
}
