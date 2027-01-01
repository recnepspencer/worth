//! `#[derive(WorthQuery)]`: parameters bound to the fields they compare
//! with, a filter, an order, the fields its rows show and a limit.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Path, Result};

use crate::ability_expr::ability;
use crate::attr::{Attrs, Entry, Value};
use crate::fields::{constant, named_fields, persisted, Field};

const KEYS: &str =
    "name, from, ability, public, filter, filter_profile, order_by(..), select(..), limit, require_index";
const FIELD_KEYS: &str = "on, cmp, overlaps, within";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let fields = named_fields(&input, "query")?;
    let name = attrs.name("acme.accounts_by_owner")?;
    let from = match attrs.take("from")? {
        Some(entry) => entry.path()?.clone(),
        None => {
            return Err(Error::new(
                attrs.span(),
                "a query reads one entity: add `from = Entity`",
            ))
        }
    };
    let authority = match (attrs.take("ability")?, attrs.flag("public")?) {
        (Some(entry), false) => {
            let ability = ability(entry.path()?)?;
            quote!(.requires(#ability))
        }
        (None, true) => quote!(.public()),
        (Some(entry), true) => {
            return Err(Error::new(
                entry.span(),
                "a query is either `public` or requires an `ability`, not both",
            ))
        }
        (None, false) => {
            return Err(Error::new(
                attrs.span(),
                "a query declares who may run it: add `ability = Read` (a built-in ability or a WorthAbilities variant such as `AcmeAbility::Audit`) or `public`; no read is authorized by omission",
            ))
        }
    };
    let mut decl = quote!(::worth_query_decl::lowering::QueryDecl::new(#name, <#from as ::worth_query_decl::lowering::WorthRow>::ROW_NAME) #authority);
    let mut bindings = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let (ident, ty, name) = (&field.ident, &field.ty, persisted(&field.ident));
        bindings.push(quote!(#ident: <#ty as ::worth_query_decl::lowering::FieldType>::read_slot(slots.get(#index).and_then(::core::option::Option::as_ref), #name)?));
    }
    let mut has_membership = false;
    let (params, values): (Vec<_>, Vec<_>) = fields
        .into_iter()
        .map(|field| param(field, &from, &mut has_membership))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .unzip();
    let construct = if has_membership {
        quote!(::core::result::Result::Err(::worth_query_decl::Error::InvalidDeclaration{item:#name.into(), reason:"expected scalar query parameters".into()}))
    } else {
        quote!(::core::result::Result::Ok(Self { #(#bindings),* }))
    };
    decl.extend(quote!(.params(&[#(#params),*])));
    let has_filter = if let Some(entry) = attrs.take("filter")? {
        let source = entry.str()?;
        decl.extend(quote!(.filter(#source)));
        true
    } else {
        false
    };
    if let Some(entry) = attrs.take("filter_profile")? {
        if !has_filter {
            return Err(Error::new(
                entry.span(),
                "`filter_profile` requires `filter = \"...\"`",
            ));
        }
        let profile = match &entry.value {
            Value::Path(path) => quote!(&#path),
            Value::Call(path) => quote!(&const { #path() }),
            Value::Flag
            | Value::Str(_)
            | Value::Int(_)
            | Value::Float(_)
            | Value::Paths(_)
            | Value::Types(_)
            | Value::Expr(_)
            | Value::Partitioned(..)
            | Value::GlobalBarrier(_)
            | Value::List(_) => {
                return Err(Error::new(
                    entry.span(),
                    "write `filter_profile = PROFILE` (a const ExpressionProfile) or `filter_profile = ExpressionProfile::engineering()`",
                ));
            }
        };
        decl.extend(quote!(.filter_profile(#profile)));
    }
    if let Some(entry) = attrs.take("order_by")? {
        let order = order(&entry, &from)?;
        decl.extend(quote!(.order(&[#(#order),*])));
    }
    if let Some(entry) = attrs.take("select")? {
        let fields = select(&entry, &from)?;
        decl.extend(quote!(.select(&[#(#fields),*])));
    }
    if let Some(entry) = attrs.take("limit")? {
        let limit: u32 = entry.int()?;
        decl.extend(quote!(.limit(#limit)));
    }
    if attrs.flag("require_index")? {
        decl.extend(quote!(.require_index()));
    }
    attrs.finish(KEYS)?;
    let ident = &input.ident;
    Ok(quote! {
        impl ::worth_query_decl::lowering::WorthQuery for #ident {
            type From = #from;
            fn from_params(slots: &[::core::option::Option<::worth_query_decl::lowering::Value>]) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                #construct
            }
            const QUERY: ::worth_query_decl::lowering::QueryDecl = #decl;
            fn into_params(self) -> ::core::result::Result<::std::vec::Vec<::worth_query_decl::lowering::QueryParam>, ::worth_query_decl::Error> {
                ::core::result::Result::Ok(::std::vec![#(#values),*])
            }
        }
    })
}

/// One parameter: the field it compares with (`on`, default its own name)
/// and the comparison (`cmp`, default `==`; `starts_with` for a text
/// prefix).
fn param(
    mut field: Field,
    from: &Path,
    has_membership: &mut bool,
) -> Result<(TokenStream, TokenStream)> {
    let reference = |path: &Path| match path.get_ident() {
        Some(id) => {
            let name = constant(id);
            quote!(<#from>::#name)
        }
        None => quote!(#path),
    };
    let target = match field.attrs.take("on")? {
        Some(entry) => reference(entry.path()?),
        None => {
            let name = constant(&field.ident);
            quote!(<#from>::#name)
        }
    };
    let overlaps = field.attrs.flag("overlaps")?;
    let within = field.attrs.take("within")?;
    let comparison = field.attrs.take("cmp")?;
    if overlaps && comparison.is_some() || !overlaps && within.is_some() {
        return Err(Error::new(
            field.ident.span(),
            "use overlaps with optional within or a scalar cmp",
        ));
    }
    let mut membership = false;
    let op =
        match comparison {
            None => quote!(Eq),
            Some(entry) => match entry.str().or_else(|_| entry.word())?.as_str() {
                "in" => {
                    membership = true; *has_membership = true;
                    quote!(Eq)
                }
                "==" | "Eq" => quote!(Eq),
                "!=" => quote!(Ne),
                "<" => quote!(Lt),
                "<=" => quote!(Le),
                ">" => quote!(Gt),
                ">=" => quote!(Ge),
                "starts_with" => quote!(StartsWith),
                _ => return Err(Error::new(
                    entry.span(),
                    "cmp is one of \"==\", \"!=\", \"<\", \"<=\", \">\", \">=\", \"in\", \"starts_with\"",
                )),
            },
        };
    let wire = crate::fields::wire(&mut field.attrs)?;
    field.attrs.finish(FIELD_KEYS)?;
    let (ty, ident, name) = (&field.ty, &field.ident, persisted(&field.ident));
    let (ty, value) = if membership {
        (
            quote!(<#ty as ::core::iter::IntoIterator>::Item),
            quote! {
                ::worth_query_decl::lowering::QueryParam::In(::core::iter::IntoIterator::into_iter(self.#ident)
                    .map(::worth_query_decl::lowering::FieldType::to_value).collect::<::core::result::Result<_,_>>()?)
            },
        )
    } else {
        (
            quote!(#ty),
            quote!(::worth_query_decl::lowering::QueryParam::Scalar(::worth_query_decl::lowering::FieldType::write_slot(self.#ident)?)),
        )
    };
    let param = if overlaps {
        let partition = match within {
            None => quote!(::core::option::Option::None),
            Some(entry) => {
                let key = reference(entry.path()?);
                quote!(::core::option::Option::Some(::worth_query_decl::lowering::ParamDecl::partition::<#from,_,_>(#key)))
            }
        };
        quote!(::worth_query_decl::lowering::ParamDecl::overlaps::<#from,#ty,_>(#name,#target,#partition))
    } else if membership {
        quote!(::worth_query_decl::lowering::ParamDecl::member::<#from, #ty, _>(#name, #target))
    } else {
        quote! {
            ::worth_query_decl::lowering::ParamDecl::new::<#from, #ty, _>(#name, #target, ::worth_query_decl::lowering::Comparison::#op)
        }
    };
    Ok((quote!(#param #wire), value))
}

/// The sort keys of `order_by(field, other = desc)`.
fn order(entry: &Entry, from: &Path) -> Result<Vec<TokenStream>> {
    entry
        .list("order_by(field, other = desc)")?
        .iter()
        .map(|key| {
            let direction = if let Value::Flag = key.value {
                quote!(Ascending)
            } else {
                match key.word()?.as_str() {
                    "asc" => quote!(Ascending),
                    "desc" => quote!(Descending),
                    _ => return Err(Error::new(key.span(), "a sort direction is `asc` or `desc`")),
                }
            };
            let field = constant(
                key.path
                    .get_ident()
                    .ok_or_else(|| Error::new(key.span(), "order by one field name"))?,
            );
            Ok(quote!(::worth_query_decl::lowering::OrderDecl::new(<#from>::#field, ::worth_query_decl::lowering::SortDirection::#direction)))
        })
        .collect()
}

/// The selected fields of `select(field, other)`.
fn select(entry: &Entry, from: &Path) -> Result<Vec<TokenStream>> {
    (entry.list("select(field, other)")?.iter())
        .map(|key| {
            let field = key
                .path
                .get_ident()
                .filter(|_| matches!(key.value, Value::Flag));
            let field = field.ok_or_else(|| Error::new(key.span(), "select field names"))?;
            let field = constant(field);
            Ok(quote!(<#from>::#field.id()))
        })
        .collect()
}
