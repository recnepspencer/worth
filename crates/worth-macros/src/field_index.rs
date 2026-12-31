//! Indexes and uniqueness declared on a field:
//! `#[worth(index(ordered, unique))]`, `index(unique_global)`,
//! `index(interval = end)`, `index(spatial)`,
//! `index(multikey)` (set elements), `index(multikey = Extractor)` (computed
//! postings over text, bytes or a blob), and `index(bm25)` /
//! `index(bm25 = Extractor, ties = field)` (ranked text).

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, Result};

use crate::attr::Value;
use crate::fields::{declared_index, persisted, position, Field};

const FORMS: &str = "ordered, unique, unique_global, interval = end, spatial, multikey, multikey = Extractor, bm25, bm25 = Extractor (ties = field)";

/// The field-declared indexes and unique constraints of one row.
#[derive(Default)]
pub(crate) struct FieldIndexes {
    pub(crate) indexes: Vec<TokenStream>,
    deadline: Option<TokenStream>,
    pub(crate) unique: Vec<TokenStream>,
}

impl FieldIndexes {
    /// The `.indexes(..)` builder call, or nothing when none is declared.
    pub(crate) fn builder(&self) -> TokenStream {
        let indexes = &self.indexes;
        if indexes.is_empty() {
            return TokenStream::new();
        }
        let deadline = &self.deadline;
        quote!(.indexes(&[#(#indexes),*]) #deadline)
    }
}

fn timestamp(ty: &syn::Type) -> bool {
    matches!(ty, syn::Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Timestamp"))
}

fn check_deadline(ty: &syn::Type) -> Result<()> {
    if timestamp(ty) {
        return Ok(());
    }
    if let syn::Type::Path(path) = ty
        && let Some(segment) = path.path.segments.last()
        && segment.ident == "Option"
        && let syn::PathArguments::AngleBracketed(args) = &segment.arguments
        && let Some(syn::GenericArgument::Type(inner)) = args.args.first()
        && timestamp(inner)
    {
        return Ok(());
    }
    Err(Error::new_spanned(
        ty,
        "valid_until requires Timestamp or Option<Timestamp>",
    ))
}

/// Only entities can declare unique constraints and validity deadlines.
pub(crate) fn take(row: &str, fields: &mut [Field], entity: bool) -> Result<FieldIndexes> {
    let mut declared = FieldIndexes::default();
    let declared_entries: Vec<_> = fields
        .iter_mut()
        .map(|field| {
            let entries = field.attrs.take_all("index");
            (field.ident.clone(), field.ty.clone(), entries)
        })
        .collect();
    for (index, (ident, ty, entries)) in declared_entries.into_iter().enumerate() {
        let field = persisted(&ident);
        let at = declared_index(index, ident.span())?;
        let mut forms = Vec::new();
        for entry in &entries {
            let Value::List(list) = &entry.value else {
                return Err(Error::new(
                    entry.span(),
                    format!("write `index(form, ...)`; forms: {FORMS}"),
                ));
            };
            if list.is_empty() {
                return Err(Error::new(
                    entry.span(),
                    format!("`index()` declares nothing; name at least one form: {FORMS}"),
                ));
            }
            forms.extend(list.iter());
        }
        let modifier = |key: &str| forms.iter().find(|entry| entry.key() == key).copied();
        let mut seen = Vec::new();
        for form in &forms {
            let key = form.key();
            if seen.contains(&key) {
                return Err(Error::new(
                    form.span(),
                    format!("`{key}` is declared twice on `{field}`"),
                ));
            }
            seen.push(key.clone());
            if key == "ties" {
                continue;
            }
            let kind = match (key.as_str(), &form.value) {
                ("unique" | "unique_global", Value::Flag) if !entity => {
                    return Err(Error::new(
                        form.span(),
                        "uniqueness is declared on entity fields",
                    ));
                }
                ("unique", Value::Flag) => {
                    declared
                        .unique
                        .push(quote!(::worth_query_decl::lowering::UniqueDecl::scoped(&[#at])));
                    continue;
                }
                ("unique_global", Value::Flag) => {
                    declared
                        .unique
                        .push(quote!(::worth_query_decl::lowering::UniqueDecl::global(&[#at])));
                    continue;
                }
                ("ordered", Value::Flag) => quote!(Ordered { fields: &[#at] }),
                ("interval", Value::Path(end)) => {
                    let end = position(fields, end)?;
                    quote!(Interval { start: #at, end: #end })
                }
                ("spatial", Value::Flag) => quote!(Spatial {
                    field: const {
                        ::core::assert!(<#ty as ::worth_query_decl::FieldType>::SHAPE.spatial_dimensions().is_some(),
                                "a spatial index keys a SpatialBox<D> field");
                        #at
                    }, partition: ::core::option::Option::None
                }),
                ("multikey", Value::Flag) => {
                    quote!(Each { field: #at, keys: ::worth_query_decl::lowering::ElementKeys::of::<#ty>() })
                }
                ("multikey", Value::Path(extractor)) => quote! {
                    Postings { field: #at, extractor: ::worth_query_decl::lowering::ExtractorDecl::of::<#extractor>() }
                },
                ("bm25", Value::Flag | Value::Path(_)) => {
                    let extractor = match &form.value {
                        Value::Path(extractor) => {
                            quote!(::core::option::Option::Some(::worth_query_decl::lowering::ExtractorDecl::of::<#extractor>()))
                        }
                        Value::Flag
                        | Value::Str(_)
                        | Value::Int(_)
                        | Value::Paths(_)
                        | Value::GlobalBarrier(_)
                        | Value::Partitioned(..)
                        | Value::Float(_)
                        | Value::Call(_)
                        | Value::List(_) => quote!(::core::option::Option::None),
                    };
                    let rank = match modifier("ties") {
                        Some(ties) => {
                            let tie = position(fields, ties.path()?)?;
                            quote!(RelevanceThen { field: #tie })
                        }
                        None => quote!(Relevance),
                    };
                    quote!(Bm25 { fields: &[#at], extractor: #extractor, rank: ::worth_query_decl::lowering::RankOrder::#rank })
                }
                _ => {
                    return Err(Error::new(
                        form.span(),
                        format!("unknown index form `{key}`; a field declares: {FORMS}"),
                    ));
                }
            };
            let name = format!("{row}.{field}.{key}");
            declared.indexes.push(quote! {
                ::worth_query_decl::lowering::IndexDecl::new(#name, #row, ::worth_query_decl::lowering::IndexKind::#kind)
            });
        }
        if let Some(slot) = fields.get_mut(index)
            && slot.attrs.flag("valid_until")?
        {
            if !entity {
                return Err(Error::new(ident.span(), "valid_until belongs to a branch entity and cannot be combined with RecordExpiry"));
            }
            if declared.deadline.is_some() {
                return Err(Error::new(
                    ident.span(),
                    "an entity declares one valid_until deadline",
                ));
            }
            check_deadline(&ty)?;
            let key = format!("{row}.{field}.ordered");
            if modifier("ordered").is_none() {
                declared.indexes.push(quote! {
                    ::worth_query_decl::lowering::IndexDecl::new(#key, #row, ::worth_query_decl::lowering::IndexKind::Ordered { fields: &[#at] })
                });
            }
            declared.deadline = Some(quote!(.valid_until(#at, #key)));
        }
        if let Some(entry) = modifier("ties")
            && !seen.iter().any(|key| key == "bm25")
        {
            return Err(Error::new(
                entry.span(),
                "`ties` qualifies `bm25`; declare `index(bm25, ties = ..)`",
            ));
        }
        if seen.iter().any(|key| key == "unique") && seen.iter().any(|key| key == "unique_global") {
            return Err(Error::new(
                ident.span(),
                format!("`{field}` is declared both `unique` (within each disclosure scope) and `unique_global` (across every scope); keep one: cross-scope uniqueness reveals that a hidden row holds the value, so it is the explicit `unique_global` opt-in"),
            ));
        }
    }
    Ok(declared)
}
