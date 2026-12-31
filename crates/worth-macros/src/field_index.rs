//! Indexes and uniqueness declared on a field:
//! `#[worth(index(ordered, unique))]`, `index(unique_global)`,
//! `index(interval = end)`, `index(spatial)`, `index(spatial, name = "...", handle = MyIndex)`,
//! `index(multikey)` (set elements), `index(multikey = Extractor)` (computed
//! postings over text, bytes or a blob), and `index(bm25)` /
//! `index(bm25 = Extractor, ties = field)` (ranked text).

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, Ident, Result, Visibility};

use crate::attr::{Entry, Value};
use crate::fields::{declared_index, persisted, position, Field};
use crate::index::{ordered_helpers, set_helpers};

const FORMS: &str = "ordered, unique, unique_global, interval = end, spatial, multikey, multikey = Extractor, bm25, bm25 = Extractor (ties = field), name = \"...\", handle = TypeName, partition = field";

/// The field-declared indexes, inline handle types, and unique constraints of one row.
#[derive(Default)]
pub(crate) struct FieldIndexes {
    pub(crate) indexes: Vec<TokenStream>,
    pub(crate) handles: TokenStream,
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

/// Only entities can declare unique constraints, inline handles, and validity deadlines.
pub(crate) fn take(
    row: &str,
    fields: &mut [Field],
    owner: Option<(&Ident, &Visibility)>,
) -> Result<FieldIndexes> {
    let entity = owner.is_some();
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
        let custom_name = match modifier("name") {
            Some(entry) => Some((entry.str()?, entry.span())),
            None => None,
        };
        let handle = match modifier("handle") {
            Some(entry) if !entity => {
                return Err(Error::new(
                    entry.span(),
                    "`handle` is declared on entity field indexes",
                ))
            }
            Some(entry) => {
                let path = entry.path()?;
                let id = path
                    .get_ident()
                    .ok_or_else(|| Error::new_spanned(path, "handle must be a single type name"))?;
                Some((id.clone(), entry.span()))
            }
            None => None,
        };
        let partition = match modifier("partition") {
            Some(entry) => {
                let pos = position(fields, entry.path()?)?;
                let p_ty = fields
                    .get(usize::from(pos))
                    .map(|f| f.ty.clone())
                    .ok_or_else(|| Error::new(entry.span(), "unknown partition field"))?;
                Some((pos, p_ty, entry.span()))
            }
            None => None,
        };
        let mut seen = Vec::new();
        let mut index_forms = Vec::new();
        for form in &forms {
            let key = form.key();
            if seen.contains(&key) {
                return Err(Error::new(
                    form.span(),
                    format!("`{key}` is declared twice on `{field}`"),
                ));
            }
            seen.push(key.clone());
            if matches!(key.as_str(), "ties" | "name" | "handle" | "partition") {
                continue;
            }
            if matches!(key.as_str(), "unique" | "unique_global") {
                if !entity {
                    return Err(Error::new(
                        form.span(),
                        "uniqueness is declared on entity fields",
                    ));
                }
                let ctor = if key == "unique" {
                    quote!(scoped)
                } else {
                    quote!(global)
                };
                declared
                    .unique
                    .push(quote!(::worth_query_decl::lowering::UniqueDecl::#ctor(&[#at])));
                continue;
            }
            index_forms.push((key, *form));
        }
        if (custom_name.is_some() || handle.is_some()) && index_forms.len() != 1 {
            let span = handle
                .as_ref()
                .map(|(_, s)| *s)
                .or_else(|| custom_name.as_ref().map(|(_, s)| *s))
                .unwrap_or_else(|| ident.span());
            return Err(Error::new(
                span,
                "`name` and `handle` require exactly one index form in `#[worth(index(...))]`",
            ));
        }
        if let Some((_, _, span)) = &partition
            && !index_forms.iter().any(|(k, _)| k == "spatial")
        {
            return Err(Error::new(
                *span,
                "`partition` qualifies `spatial`; declare `index(spatial, partition = ..)`",
            ));
        }
        for (key, form) in index_forms {
            let name = match &custom_name {
                Some((custom, _)) => custom.clone(),
                None => format!("{row}.{field}.{key}"),
            };
            let ctx = InlineFormCtx {
                at,
                ty: &ty,
                fields,
                partition: partition.as_ref(),
            };
            let (kind, probe_ty, lower_probe, helpers, key_check) =
                lower_inline_form(&key, form, &ctx, &modifier)?;
            declared.handles.extend(key_check);
            let decl_tokens = quote! {
                ::worth_query_decl::lowering::IndexDecl::new(#name, #row, ::worth_query_decl::lowering::IndexKind::#kind)
            };
            declared.indexes.push(decl_tokens.clone());
            if let (Some((handle_ident, _)), Some((entity_ident, vis))) = (&handle, owner) {
                let helper_impl = if helpers.is_empty() {
                    TokenStream::new()
                } else {
                    quote! {
                        #[allow(dead_code)]
                        impl #handle_ident {
                            #helpers
                        }
                    }
                };
                declared.handles.extend(quote! {
                    #vis struct #handle_ident;
                    impl ::worth_query_decl::lowering::WorthIndex for #handle_ident {
                        type On = #entity_ident;
                        type Probe = #probe_ty;
                        const INDEX: ::worth_query_decl::lowering::IndexDecl = #decl_tokens;
                        fn lower_probe(probe: Self::Probe) -> ::core::result::Result<::worth_query_decl::lowering::RawIndexProbe, ::worth_query_decl::Error> {
                            #lower_probe
                        }
                    }
                    #helper_impl
                    impl ::worth_query_decl::__macro::InlineIndexOf<#entity_ident> for #handle_ident {}
                    impl<P> ::worth_query_decl::__macro::ListedIn<P, ::worth_query_decl::lowering::Index> for #handle_ident
                    where
                        #entity_ident: ::worth_query_decl::__macro::ListedIn<P, ::worth_query_decl::lowering::Entity>,
                    {
                        type Part = <#entity_ident as ::worth_query_decl::__macro::ListedIn<P, ::worth_query_decl::lowering::Entity>>::Part;
                        type At = <#entity_ident as ::worth_query_decl::__macro::ListedIn<P, ::worth_query_decl::lowering::Entity>>::At;
                    }
                });
            }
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

struct InlineFormCtx<'a> {
    at: u16,
    ty: &'a syn::Type,
    fields: &'a [Field],
    partition: Option<&'a (u16, syn::Type, proc_macro2::Span)>,
}

type FormTokens = (
    TokenStream,
    TokenStream,
    TokenStream,
    TokenStream,
    TokenStream,
);

fn lower_inline_form<'a>(
    key: &str,
    form: &Entry,
    ctx: &InlineFormCtx<'_>,
    modifier: &impl Fn(&str) -> Option<&'a Entry>,
) -> Result<FormTokens> {
    let (at, ty, fields, partition) = (ctx.at, ctx.ty, ctx.fields, ctx.partition);
    let kd = |t: &syn::Type| quote::quote_spanned!(t.span()=> const _: fn() = || { fn key_domain<K: ::worth_query_decl::__macro::KeyDomain>() {} key_domain::<#t>(); };);
    use syn::spanned::Spanned;
    match (key, &form.value) {
        ("ordered", Value::Flag) => {
            let inner = crate::fields::option_inner(ty).unwrap_or(ty);
            Ok((
                quote!(Ordered { fields: &[#at] }),
                quote!(::worth_query_decl::lowering::OrderedProbe<#inner>),
                quote!(::worth_query_decl::lowering::lower_ordered_probe(probe)),
                ordered_helpers(&quote!(#inner)),
                kd(inner),
            ))
        }
        ("interval", Value::Path(end)) => {
            let end = position(fields, end)?;
            Ok((
                quote!(Interval { start: #at, end: #end }),
                quote!(#ty),
                quote!(::worth_query_decl::lowering::lower_interval_probe(probe)),
                quote!(pub fn stab(point: #ty) -> #ty { point }),
                kd(ty),
            ))
        }
        ("spatial", Value::Flag) => {
            let area = quote!(const {
                ::core::assert!(
                    <#ty as ::worth_query_decl::lowering::FieldType>::SHAPE.spatial_dimensions().is_some(),
                    "a spatial index keys a SpatialBox<D> field"
                );
                #at
            });
            match partition {
                Some((p_at, p_ty, _)) => Ok((
                    quote!(Spatial {
                        field: #area,
                        partition: ::core::option::Option::Some(const {
                            ::core::assert!(
                                <#p_ty as ::worth_query_decl::lowering::FieldType>::SHAPE.is_key_domain()
                                    && <#p_ty as ::worth_query_decl::lowering::FieldType>::SHAPE.kind().is_ordered(),
                                "a spatial partition requires an equality key"
                            );
                            #p_at
                        })
                    }),
                    quote!((#p_ty, #ty)),
                    quote!(::worth_query_decl::lowering::lower_partitioned_spatial_probe(probe)),
                    quote!(pub fn overlapping_in(partition: #p_ty, area: #ty) -> (#p_ty, #ty) { (partition, area) }),
                    kd(p_ty),
                )),
                None => Ok((
                    quote!(Spatial { field: #area, partition: ::core::option::Option::None }),
                    quote!(#ty),
                    quote!(::worth_query_decl::lowering::lower_spatial_probe(probe)),
                    quote!(pub fn overlapping(area: #ty) -> #ty { area }),
                    TokenStream::new(),
                )),
            }
        }
        ("multikey", Value::Flag) => {
            let elem = quote!(<#ty as ::worth_query_decl::lowering::MultikeyField>::Element);
            Ok((
                quote!(Each { field: #at, keys: ::worth_query_decl::lowering::ElementKeys::of::<#ty>() }),
                quote!(::worth_query_decl::lowering::SetProbe<#elem>),
                quote!(::worth_query_decl::lowering::lower_set_probe(probe)),
                set_helpers(&elem),
                TokenStream::new(),
            ))
        }
        ("multikey", Value::Path(extractor)) => {
            let elem = quote!(<#extractor as ::worth_query_decl::WorthExtractor>::Key);
            Ok((
                quote!(Postings { field: #at, extractor: ::worth_query_decl::lowering::ExtractorDecl::of::<#extractor>() }),
                quote!(::worth_query_decl::lowering::SetProbe<#elem>),
                quote!(::worth_query_decl::lowering::lower_set_probe(probe)),
                set_helpers(&elem),
                TokenStream::new(),
            ))
        }
        ("bm25", Value::Flag | Value::Path(_)) => {
            let extractor = if let Value::Path(extractor) = &form.value {
                quote!(::core::option::Option::Some(::worth_query_decl::lowering::ExtractorDecl::of::<#extractor>()))
            } else {
                quote!(::core::option::Option::None)
            };
            let rank = match modifier("ties") {
                Some(ties) => {
                    let tie = position(fields, ties.path()?)?;
                    quote!(RelevanceThen { field: #tie })
                }
                None => quote!(Relevance),
            };
            Ok((
                quote!(Bm25 { fields: &[#at], extractor: #extractor, rank: ::worth_query_decl::lowering::RankOrder::#rank }),
                quote!(::worth_query_decl::lowering::NoProbe),
                quote!(match probe {}),
                TokenStream::new(),
                TokenStream::new(),
            ))
        }
        _ => Err(Error::new(
            form.span(),
            format!("unknown index form `{key}`; a field declares: {FORMS}"),
        )),
    }
}
