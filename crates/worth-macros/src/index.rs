//! `#[derive(WorthManagedIndex)]` (one key per row: ordered, interval) and
//! `#[derive(WorthMultikeyIndex)]` (many keys per row: spatial grid, BM25,
//! set elements, computed postings).

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Ident, Path, Result};

use crate::attr::{Attrs, Entry};
use crate::fields::{constant, named_fields};

const MANAGED: &str =
    "index, on, ordered(..), interval(start, end), group_sum(owner, bucket, amount), unit";
const MULTIKEY: &str = "index, on, spatial(field), spatial(partition; field), bm25(..), each(field), postings(field), extract";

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
        Ok(quote!(<#on>::#constant.position()))
    };
    let fields =
        |entry: &Entry| -> Result<Vec<TokenStream>> { entry.names()?.iter().map(field).collect() };
    let mut companion = TokenStream::new();
    let mut kinds = Vec::new();
    let (accepted, keys): (_, &[&str]) = if multikey {
        (MULTIKEY, &["spatial", "bm25", "each", "postings"])
    } else {
        (MANAGED, &["ordered", "interval", "group_sum"])
    };
    let extract = match attrs.take("extract")? {
        Some(entry) => {
            let extractor = entry.path()?;
            Some((
                quote!(::worth_query_decl::ExtractorDecl::of::<#extractor>()),
                entry.span(),
            ))
        }
        None => None,
    };
    for &key in keys {
        let Some(entry) = attrs.take(key)? else {
            continue;
        };
        if key == "spatial" {
            let ident = &input.ident;
            // Force the field checks even when no program consumes this index.
            companion = quote!(const _: ::worth_query_decl::IndexDecl = <#ident as ::worth_query_decl::WorthIndex>::INDEX;);
            kinds.push((spatial(&on, &entry)?, entry.span(), key));
            continue;
        }
        let keys = fields(&entry)?;
        let kind = match (key, keys.as_slice()) {
            ("ordered", _) => quote!(Ordered { fields: &[#(#keys),*] }),
            ("bm25", _) => {
                let extractor = match &extract {
                    Some((extractor, _)) => quote!(::core::option::Option::Some(#extractor)),
                    None => quote!(::core::option::Option::None),
                };
                quote!(Bm25 { fields: &[#(#keys),*], extractor: #extractor, rank: ::worth_query_decl::RankOrder::Relevance })
            }
            ("postings", [field]) => {
                let Some((extractor, _)) = &extract else {
                    return Err(Error::new(entry.span(), "computed postings name their extractor: add `extract = Extractor` (a WorthExtractor)"));
                };
                quote!(Postings { field: #field, extractor: #extractor })
            }
            ("group_sum", [owner, bucket, amount]) => {
                let unit = attrs.name("unit", "acme.usd_cent")?;
                let handles = entry
                    .names()?
                    .iter()
                    .map(|path| {
                        path.get_ident()
                            .map(constant)
                            .ok_or_else(|| Error::new_spanned(path, "name one field"))
                    })
                    .collect::<Result<Vec<_>>>()?;
                let [via, key, value] = handles.as_slice() else {
                    return Err(Error::new(entry.span(), "expected (owner, bucket, amount)"));
                };
                let ident = &input.ident;
                companion = quote! {
                    impl ::worth_query_decl::GroupIndex for #ident {
                        type Owner = <#on as ::worth_query_decl::ClassChild>::Owner;
                    }
                    const _: ::worth_query_decl::FieldRef<#on, ::worth_query_decl::EntityRef<
                        <#ident as ::worth_query_decl::GroupIndex>::Owner>,
                        { <#on as ::worth_query_decl::ClassChild>::VIA }> = <#on>::#via;
                    const _: ::worth_query_decl::FieldRef<#on, i64, { #bucket }> = <#on>::#key;
                    const _: ::worth_query_decl::FieldRef<#on, i64, { #amount }> = <#on>::#value;
                };
                quote!(GroupSum { owner: #owner, bucket: #bucket, amount: #amount, unit: #unit })
            }
            ("group_sum", _) => {
                return Err(Error::new(entry.span(), "expected (owner, bucket, amount)"))
            }
            ("interval", [start, end]) => quote!(Interval { start: #start, end: #end }),
            ("each", [field]) => {
                let named = entry.names()?;
                let [name] = named.as_slice() else {
                    return Err(Error::new(entry.span(), "name one field"));
                };
                let ident = name
                    .get_ident()
                    .ok_or_else(|| Error::new_spanned(name, "name one field"))?;
                let constant = constant(ident);
                let keys = quote!(<#on>::#constant.element_keys());
                quote!(Each { field: #field, keys: #keys })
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
        kinds.push((kind, entry.span(), key));
    }
    if let Some((_, span)) = &extract
        && !reads_extractor(&kinds)
    {
        return Err(Error::new(
            *span,
            "`extract` feeds a `bm25(..)` or `postings(field)` index",
        ));
    }
    let kind = match kinds.as_slice() {
        [(kind, _, _)] => kind,
        _ => {
            let other = if multikey {
                "`spatial(field)`, `spatial(partition; field)`, `bm25(field, ...)`, `each(field)` or `postings(field)`"
            } else {
                "`ordered(field, ...)`, `interval(start, end)` or `group_sum(owner, bucket, amount)`"
            };
            let span = kinds
                .get(1)
                .map_or_else(|| attrs.span(), |(_, span, _)| *span);
            return Err(Error::new(
                span,
                format!("declare exactly one key form: {other}"),
            ));
        }
    };
    attrs.finish(accepted)?;
    let ident = &input.ident;
    Ok(quote! {
        #companion
        impl ::worth_query_decl::WorthIndex for #ident {
            type On = #on;
            const INDEX: ::worth_query_decl::IndexDecl = ::worth_query_decl::IndexDecl::new(
                #name,
                <#on as ::worth_query_decl::WorthRow>::ROW_NAME,
                ::worth_query_decl::IndexKind::#kind,
            );
        }
    })
}

/// Whether the one declared key form reads an extractor.
fn reads_extractor(kinds: &[(TokenStream, proc_macro2::Span, &str)]) -> bool {
    kinds
        .iter()
        .any(|(_, _, key)| matches!(*key, "bm25" | "postings"))
}

fn spatial(on: &Path, entry: &Entry) -> Result<TokenStream> {
    let handle = |name: &Path| {
        name.get_ident()
            .map(constant)
            .ok_or_else(|| Error::new_spanned(name, "name one field"))
    };
    let (area, partition) = if let crate::attr::Value::Partitioned(key, area) = &entry.value {
        let key = handle(key)?;
        let partition = quote!({
            const fn partition<T: ::worth_query_decl::FieldType + ::core::cmp::Eq, const F: u16>(
                field: ::worth_query_decl::FieldRef<#on, T, F>,
            ) -> u16 {
                assert!(T::SHAPE.is_key() && T::SHAPE.kind().is_ordered(),
                        "a spatial partition requires an equality key");
                field.position()
            }
            ::core::option::Option::Some(partition(<#on>::#key))
        });
        (handle(area)?, partition)
    } else {
        let names = entry.names()?;
        let [area] = names.as_slice() else {
            return Err(Error::new(
                entry.span(),
                "expected spatial(area) or spatial(partition; area)",
            ));
        };
        (handle(area)?, quote!(::core::option::Option::None))
    };
    Ok(quote!(Spatial {
        field: {
            const fn area<T: ::worth_query_decl::FieldType, const F: u16>(
                field: ::worth_query_decl::FieldRef<#on, T, F>,
            ) -> u16 {
                assert!(T::SHAPE.spatial_dimensions().is_some(),
                        "a spatial index keys a SpatialBox<D> field");
                field.position()
            }
            area(<#on>::#area)
        },
        partition: #partition
    }))
}
