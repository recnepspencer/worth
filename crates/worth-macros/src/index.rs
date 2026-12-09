//! `#[derive(WorthManagedIndex)]` (one key per row: ordered, interval) and
//! `#[derive(WorthMultikeyIndex)]` (many keys per row: spatial grid, BM25,
//! set elements).

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Ident, Path, Result};

use crate::attr::{Attrs, Entry};
use crate::fields::{constant, named_fields};

const MANAGED: &str = "index, on, ordered(..), interval(start, end)";
const MULTIKEY: &str = "index, on, spatial(field), levels, bm25(..), each(field)";

pub(crate) fn managed(input: DeriveInput) -> Result<TokenStream> {
    derive(input, false)
}

pub(crate) fn multikey(input: DeriveInput) -> Result<TokenStream> {
    derive(input, true)
}

fn derive(input: DeriveInput, multikey: bool) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !named_fields(&input, "index")?.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "an index is a unit struct; its keys come from the indexed entity",
        ));
    }
    let name = attrs.name("index", "acme.accounts_by_owner")?;
    let on = match attrs.take("on")? {
        Some(entry) => entry.path()?.clone(),
        None => {
            return Err(Error::new(
                attrs.span(),
                "an index names the entity it indexes: add `on = Entity`",
            ))
        }
    };
    let field = |field: &Path| -> Result<TokenStream> {
        let ident: &Ident = field
            .get_ident()
            .ok_or_else(|| Error::new_spanned(field, "name one field"))?;
        let constant = constant(ident);
        Ok(quote!(<#on>::#constant.index() as u16))
    };
    let fields =
        |entry: &Entry| -> Result<Vec<TokenStream>> { entry.names()?.iter().map(field).collect() };
    let mut kinds = Vec::new();
    let (accepted, keys): (_, &[&str]) = if multikey {
        (MULTIKEY, &["spatial", "bm25", "each"])
    } else {
        (MANAGED, &["ordered", "interval"])
    };
    for &key in keys {
        let Some(entry) = attrs.take(key)? else {
            continue;
        };
        let keys = fields(&entry)?;
        let kind = match (key, keys.as_slice()) {
            ("ordered", _) => quote!(Ordered { fields: &[#(#keys),*] }),
            ("bm25", _) => quote!(Bm25 { fields: &[#(#keys),*] }),
            ("interval", [start, end]) => quote!(Interval { start: #start, end: #end }),
            ("each", [field]) => quote!(Each { field: #field }),
            ("spatial", [field]) => {
                let levels: u8 = attrs.take("levels")?.map_or(Ok(16), |entry| entry.int())?;
                quote!(Spatial { field: #field, levels: #levels })
            }
            (key, _) => {
                return Err(Error::new(
                    entry.span(),
                    format!(
                        "`{key}` takes {}",
                        if key == "interval" {
                            "(start, end)"
                        } else {
                            "one field"
                        }
                    ),
                ))
            }
        };
        kinds.push((kind, entry.span()));
    }
    let kind = match kinds.as_slice() {
        [(kind, _)] => kind,
        _ => {
            let other = if multikey {
                "`spatial(field)`, `bm25(field, ...)` or `each(field)`"
            } else {
                "`ordered(field, ...)` or `interval(start, end)`"
            };
            let span = kinds.get(1).map_or_else(|| attrs.span(), |(_, span)| *span);
            return Err(Error::new(
                span,
                format!("declare exactly one key form: {other}"),
            ));
        }
    };
    attrs.finish(accepted)?;
    let ident = &input.ident;
    Ok(quote! {
        impl ::worth_query_decl::WorthIndex for #ident {
            type On = #on;
            const INDEX: ::worth_query_decl::IndexDecl = ::worth_query_decl::IndexDecl::new(
                #name,
                <#on as ::worth_query_decl::WorthRow>::NAME,
                ::worth_query_decl::IndexKind::#kind,
            );
        }
    })
}
