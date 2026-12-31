//! `#[derive(WorthIndex)]`: one unified typed index derive covering
//! `ordered(..)`, `interval(start, end)`, `spatial(field)`,
//! `spatial(partition; field)`, `bm25(..)`, `each(field)`, and
//! `postings(field)` with `extract = Extractor`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Ident, Path, Result};

use crate::attr::{Attrs, Entry, Value};
use crate::fields::{constant, named_fields};

const KEYS: &str = "name, on, ordered(..), interval(start, end), spatial(field), spatial(partition; field), bm25(..), each(field), postings(field), extract";

struct Built {
    kind: TokenStream,
    probe_ty: TokenStream,
    lower_probe: TokenStream,
    helpers: TokenStream,
    checks: TokenStream,
    span: proc_macro2::Span,
    tag: &'static str,
}

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !named_fields(&input, "index")?.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "an index is a unit struct; its keys come from the indexed entity",
        ));
    }
    let name = attrs.name("acme.accounts_by_owner")?;
    let on = match attrs.take("on")? {
        Some(entry) => entry.path()?.clone(),
        None => {
            return Err(Error::new(
                attrs.span(),
                "an index names the entity it indexes: add `on = Entity`",
            ))
        }
    };
    let extract = match attrs.take("extract")? {
        Some(entry) => Some((entry.path()?.clone(), entry.span())),
        None => None,
    };
    let mut built = Vec::new();
    for key in ["ordered", "interval", "spatial", "bm25", "each", "postings"] {
        let Some(entry) = attrs.take(key)? else {
            continue;
        };
        built.push(build_kind(key, &on, &entry, extract.as_ref())?);
    }
    if let Some((_, span)) = &extract
        && !built.iter().any(|b| matches!(b.tag, "bm25" | "postings"))
    {
        return Err(Error::new(
            *span,
            "`extract` feeds a `bm25(..)` or `postings(field)` index",
        ));
    }
    let chosen = match built.as_slice() {
        [one] => one,
        _ => {
            let span = built.get(1).map_or_else(|| attrs.span(), |item| item.span);
            return Err(Error::new(
                span,
                "declare exactly one key form: `ordered(field, ...)`, `interval(start, end)`, `spatial(field)`, `spatial(partition; field)`, `bm25(field, ...)`, `each(field)` or `postings(field)`",
            ));
        }
    };
    attrs.finish(KEYS)?;
    let ident = &input.ident;
    let Built {
        kind,
        probe_ty,
        lower_probe,
        helpers,
        checks,
        ..
    } = chosen;
    let helper_impl = if helpers.is_empty() {
        TokenStream::new()
    } else {
        quote! {
            #[allow(dead_code)]
            impl #ident {
                #helpers
            }
        }
    };
    Ok(quote! {
        #checks
        impl ::worth_query_decl::lowering::WorthIndex for #ident {
            type On = #on;
            type Probe = #probe_ty;
            const INDEX: ::worth_query_decl::lowering::IndexDecl = ::worth_query_decl::lowering::IndexDecl::new(
                #name,
                <#on as ::worth_query_decl::lowering::WorthRow>::ROW_NAME,
                ::worth_query_decl::lowering::IndexKind::#kind,
            );
            fn lower_probe(probe: Self::Probe) -> ::core::result::Result<::worth_query_decl::lowering::RawIndexProbe, ::worth_query_decl::Error> {
                #lower_probe
            }
        }
        #helper_impl
    })
}

fn field_const(path: &Path) -> Result<Ident> {
    path.get_ident()
        .map(constant)
        .ok_or_else(|| Error::new_spanned(path, "name one field"))
}

fn field_pos(on: &Path, path: &Path) -> Result<TokenStream> {
    let c = field_const(path)?;
    Ok(quote!(<#on>::#c.position()))
}

fn field_key_ty(on: &Path, path: &Path) -> Result<TokenStream> {
    let c = field_const(path)?;
    Ok(quote!(<#on as ::worth_query_decl::lowering::GroupField<{ <#on>::#c.position() }>>::Key))
}

fn field_ty(on: &Path, path: &Path) -> Result<TokenStream> {
    let c = field_const(path)?;
    Ok(quote!(<#on as ::worth_query_decl::lowering::GroupField<{ <#on>::#c.position() }>>::Value))
}

fn build_kind(
    key: &'static str,
    on: &Path,
    entry: &Entry,
    extract: Option<&(Path, proc_macro2::Span)>,
) -> Result<Built> {
    let span = entry.span();
    match key {
        "spatial" => build_spatial(on, entry),
        "ordered" => {
            let names = entry.names()?;
            let positions: Vec<_> = names
                .iter()
                .map(|n| field_pos(on, n))
                .collect::<Result<_>>()?;
            let types: Vec<_> = names
                .iter()
                .map(|n| field_key_ty(on, n))
                .collect::<Result<_>>()?;
            let key_ty = match types.as_slice() {
                [one] => quote!(#one),
                many => quote!((#(#many),*)),
            };
            let helpers = ordered_helpers(&key_ty);
            Ok(Built {
                kind: quote!(Ordered { fields: &[#(#positions),*] }),
                probe_ty: quote!(::worth_query_decl::lowering::OrderedProbe<#key_ty>),
                lower_probe: quote!(::worth_query_decl::lowering::lower_ordered_probe(probe)),
                helpers,
                checks: TokenStream::new(),
                span,
                tag: key,
            })
        }
        "interval" => {
            let names = entry.names()?;
            let [start, end] = names.as_slice() else {
                return Err(Error::new(span, "`interval` takes `(start, end)`"));
            };
            let (s_pos, e_pos) = (field_pos(on, start)?, field_pos(on, end)?);
            let (s_ty, e_ty) = (field_ty(on, start)?, field_ty(on, end)?);
            let checks = quote! {
                const _: fn(#s_ty) -> #e_ty = |value| value;
            };
            Ok(Built {
                kind: quote!(Interval { start: #s_pos, end: #e_pos }),
                probe_ty: s_ty.clone(),
                lower_probe: quote!(::worth_query_decl::lowering::lower_interval_probe(probe)),
                helpers: quote! {
                    pub fn stab(point: #s_ty) -> #s_ty { point }
                },
                checks,
                span,
                tag: key,
            })
        }
        "each" => {
            let names = entry.names()?;
            let [name] = names.as_slice() else {
                return Err(Error::new(span, "`each` takes one field"));
            };
            let pos = field_pos(on, name)?;
            let c = field_const(name)?;
            let ty = field_ty(on, name)?;
            let elem = quote!(<#ty as ::worth_query_decl::lowering::MultikeyField>::Element);
            let helpers = set_helpers(&elem);
            Ok(Built {
                kind: quote!(Each { field: #pos, keys: <#on>::#c.element_keys() }),
                probe_ty: quote!(::worth_query_decl::lowering::SetProbe<#elem>),
                lower_probe: quote!(::worth_query_decl::lowering::lower_set_probe(probe)),
                helpers,
                checks: TokenStream::new(),
                span,
                tag: key,
            })
        }
        "postings" => {
            let names = entry.names()?;
            let [name] = names.as_slice() else {
                return Err(Error::new(span, "`postings` takes one field"));
            };
            let Some((extractor, _)) = extract else {
                return Err(Error::new(
                    span,
                    "computed postings name their extractor: add `extract = Extractor` (a WorthExtractor)",
                ));
            };
            let pos = field_pos(on, name)?;
            let elem = quote!(<#extractor as ::worth_query_decl::WorthExtractor>::Key);
            let helpers = set_helpers(&elem);
            Ok(Built {
                kind: quote!(Postings { field: #pos, extractor: ::worth_query_decl::lowering::ExtractorDecl::of::<#extractor>() }),
                probe_ty: quote!(::worth_query_decl::lowering::SetProbe<#elem>),
                lower_probe: quote!(::worth_query_decl::lowering::lower_set_probe(probe)),
                helpers,
                checks: TokenStream::new(),
                span,
                tag: key,
            })
        }
        "bm25" => {
            let names = entry.names()?;
            let positions: Vec<_> = names
                .iter()
                .map(|n| field_pos(on, n))
                .collect::<Result<_>>()?;
            let extractor = match extract {
                Some((extractor, _)) => {
                    quote!(::core::option::Option::Some(::worth_query_decl::lowering::ExtractorDecl::of::<#extractor>()))
                }
                None => quote!(::core::option::Option::None),
            };
            Ok(Built {
                kind: quote!(Bm25 { fields: &[#(#positions),*], extractor: #extractor, rank: ::worth_query_decl::lowering::RankOrder::Relevance }),
                probe_ty: quote!(::worth_query_decl::lowering::NoProbe),
                lower_probe: quote!(match probe {}),
                helpers: TokenStream::new(),
                checks: TokenStream::new(),
                span,
                tag: key,
            })
        }
        _ => Err(Error::new(span, "unsupported index kind")),
    }
}

fn build_spatial(on: &Path, entry: &Entry) -> Result<Built> {
    let span = entry.span();
    let (area, partition) = if let Value::Partitioned(key, area) = &entry.value {
        (area.clone(), Some(key.clone()))
    } else {
        let names = entry.names()?;
        let [area] = names.as_slice() else {
            return Err(Error::new(
                span,
                "expected spatial(area) or spatial(partition; area)",
            ));
        };
        (area.clone(), None)
    };
    let area_c = field_const(&area)?;
    let area_ty = field_ty(on, &area)?;
    let area_check = quote!({
        const fn area<T: ::worth_query_decl::lowering::FieldType, const F: u16>(
            field: ::worth_query_decl::lowering::FieldRef<#on, T, F>,
        ) -> u16 {
            ::core::assert!(
                T::SHAPE.spatial_dimensions().is_some(),
                "a spatial index keys a SpatialBox<D> field"
            );
            field.position()
        }
        area(<#on>::#area_c)
    });
    match partition {
        Some(part) => {
            let part_c = field_const(&part)?;
            let part_ty = field_ty(on, &part)?;
            let part_check = quote!({
                const fn partition<T: ::worth_query_decl::lowering::FieldType + ::worth_query_decl::__macro::KeyDomain + ::core::cmp::Eq, const F: u16>(
                    field: ::worth_query_decl::lowering::FieldRef<#on, T, F>,
                ) -> u16 {
                    ::core::assert!(
                        T::SHAPE.is_key_domain() && T::SHAPE.kind().is_ordered(),
                        "a spatial partition requires an equality key"
                    );
                    field.position()
                }
                ::core::option::Option::Some(partition(<#on>::#part_c))
            });
            Ok(Built {
                kind: quote!(Spatial { field: #area_check, partition: #part_check }),
                probe_ty: quote!((#part_ty, #area_ty)),
                lower_probe: quote!(
                    ::worth_query_decl::lowering::lower_partitioned_spatial_probe(probe)
                ),
                helpers: quote! {
                    pub fn overlapping_in(partition: #part_ty, area: #area_ty) -> (#part_ty, #area_ty) {
                        (partition, area)
                    }
                },
                checks: TokenStream::new(),
                span,
                tag: "spatial",
            })
        }
        None => Ok(Built {
            kind: quote!(Spatial { field: #area_check, partition: ::core::option::Option::None }),
            probe_ty: area_ty.clone(),
            lower_probe: quote!(::worth_query_decl::lowering::lower_spatial_probe(probe)),
            helpers: quote! {
                pub fn overlapping(area: #area_ty) -> #area_ty { area }
            },
            checks: TokenStream::new(),
            span,
            tag: "spatial",
        }),
    }
}

pub(crate) fn ordered_helpers(key_ty: &TokenStream) -> TokenStream {
    quote! {
        pub fn exact(key: #key_ty) -> ::worth_query_decl::lowering::OrderedProbe<#key_ty> {
            ::worth_query_decl::lowering::OrderedProbe::exact(key)
        }
        pub fn pred(key: #key_ty) -> ::worth_query_decl::lowering::OrderedProbe<#key_ty> {
            ::worth_query_decl::lowering::OrderedProbe::pred(key)
        }
        pub fn succ(key: #key_ty) -> ::worth_query_decl::lowering::OrderedProbe<#key_ty> {
            ::worth_query_decl::lowering::OrderedProbe::succ(key)
        }
    }
}

pub(crate) fn set_helpers(elem_ty: &TokenStream) -> TokenStream {
    quote! {
        pub fn exact(key: #elem_ty) -> ::worth_query_decl::lowering::SetProbe<#elem_ty> {
            ::worth_query_decl::lowering::SetProbe::exact(key)
        }
        pub fn any(keys: impl ::core::iter::IntoIterator<Item = #elem_ty>) -> ::worth_query_decl::lowering::SetProbe<#elem_ty> {
            ::worth_query_decl::lowering::SetProbe::any(keys)
        }
        pub fn all(keys: impl ::core::iter::IntoIterator<Item = #elem_ty>) -> ::worth_query_decl::lowering::SetProbe<#elem_ty> {
            ::worth_query_decl::lowering::SetProbe::all(keys)
        }
        pub fn range(low: #elem_ty, high: #elem_ty) -> ::worth_query_decl::lowering::SetProbe<#elem_ty> {
            ::worth_query_decl::lowering::SetProbe::range(low, high)
        }
    }
}
