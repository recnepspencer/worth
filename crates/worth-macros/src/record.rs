//! `#[derive(WorthRecord)]`: an aspect of an entity, or a keyed record.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::attr::Attrs;
use crate::field_index;
use crate::fields::{emit_row, named_fields, position, RowMode};
use crate::schema::row_scope;

const KEYS: &str = "name, version, aspect_of, scope, key(..), access, expiring, ttl_secs, governed";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let mut fields = named_fields(&input, "record")?;
    let name = attrs.name("acme.account.frozen")?;
    let version = attrs.version()?;
    let ident = &input.ident;
    let indexes = field_index::take(&name, &mut fields, None)?.builder();
    let row = emit_row(&input, &name, version, &mut fields, RowMode::Record)?;
    let mut owned = false;
    let mut governed = false;
    let mut expiring: Option<Option<u64>> = None;
    let (placement, aspect, key_ty, encode_key) = match attrs.take("aspect_of")? {
        Some(entry) => {
            for extra in ["scope", "key", "access", "expiring", "ttl_secs", "governed"] {
                if let Some(extra) = attrs.take(extra)? {
                    return Err(Error::new(
                        extra.span(),
                        format!("an aspect lives in its entity's row and scope; remove `{}`, or drop `aspect_of` for a keyed record", extra.key()),
                    ));
                }
            }
            let of = entry.path()?;
            (
                quote!(aspect(NAME, VERSION, <#of as ::worth_query_decl::lowering::WorthRow>::ROW_NAME)),
                quote!(impl ::worth_query_decl::lowering::WorthAspect for #ident { type Of = #of; }),
                quote!(()),
                quote!(::core::result::Result::Ok(::std::vec::Vec::new())),
            )
        }
        None => {
            let scope = row_scope(&mut attrs, "home")?;
            owned = is_owned(&mut attrs)?;
            governed = attrs.flag("governed")?;
            if governed && !scope.to_string().contains("Home") {
                return Err(Error::new(
                    attrs.span(),
                    "`governed` applies only to `scope = home` keyed records",
                ));
            }
            expiring = parse_expiry(&mut attrs, &scope)?;
            let key = attrs.take("key")?.ok_or_else(|| {
                Error::new(attrs.span(), "a keyed record names its key: add `key(field, ...)`, or `aspect_of = Entity` for an aspect")
            })?;
            let key_names = key.names()?;
            let indexes = key_names
                .iter()
                .map(|name| position(&fields, name))
                .collect::<Result<Vec<_>>>()?;
            let key_types: Vec<_> = indexes
                .iter()
                .map(|&idx| {
                    fields
                        .get(usize::from(idx))
                        .map(|f| f.ty.clone())
                        .ok_or_else(|| Error::new(key.span(), "invalid key field"))
                })
                .collect::<Result<Vec<_>>>()?;
            let (key_ty, encode_key) = match key_types.as_slice() {
                [single] => (
                    quote!(#single),
                    quote!(::core::result::Result::Ok(::std::vec![
                        ::worth_query_decl::lowering::FieldType::to_value(
                            ::core::clone::Clone::clone(key)
                        )?
                    ])),
                ),
                many => {
                    let tuple_idx: Vec<_> = (0..many.len()).map(syn::Index::from).collect();
                    (
                        quote!((#(#many),*)),
                        quote!(::core::result::Result::Ok(::std::vec![
                            #(::worth_query_decl::lowering::FieldType::to_value(::core::clone::Clone::clone(&key.#tuple_idx))?),*
                        ])),
                    )
                }
            };
            (
                quote!(keyed(NAME, VERSION, #scope, &[#(#indexes),*])),
                TokenStream::new(),
                key_ty,
                encode_key,
            )
        }
    };
    attrs.finish(KEYS)?;
    let (access, narrowed) = match owned {
        true => (quote!(Owned), quote!(.owned())),
        false => (quote!(BranchRead), TokenStream::new()),
    };
    let (expiry_ty, expiry_call) = match expiring {
        None => (quote!(Permanent), TokenStream::new()),
        Some(None) => (quote!(Expiring), quote!(.expiring())),
        Some(Some(secs)) => (quote!(Expiring), quote!(.ttl_secs(#secs))),
    };
    let (writer_ty, writer_call) = match governed {
        true => (quote!(GovernanceWritten), quote!(.governed())),
        false => (quote!(ActionWritten), TokenStream::new()),
    };
    Ok(quote! {
        #row
        impl ::worth_query_decl::lowering::WorthRecord for #ident {
            const RECORD: ::worth_query_decl::lowering::RecordDecl = {
                const NAME: &str = <#ident as ::worth_query_decl::lowering::WorthRow>::ROW_NAME;
                const VERSION: u16 = <#ident as ::worth_query_decl::lowering::WorthRow>::VERSION;
                ::worth_query_decl::lowering::RecordDecl::#placement
                    .fields(<#ident as ::worth_query_decl::lowering::WorthRow>::FIELDS)
                    #narrowed
                    #expiry_call
                    #writer_call
                    #indexes
            };
            type Key = #key_ty;
            type Access = ::worth_query_decl::lowering::#access;
            type Expiry = ::worth_query_decl::lowering::#expiry_ty;
            type Writer = ::worth_query_decl::lowering::#writer_ty;
            fn encode_record_key(key: &Self::Key) -> ::core::result::Result<::std::vec::Vec<::worth_query_decl::lowering::Value>, ::worth_query_decl::Error> {
                #encode_key
            }
        }
        #aspect
    })
}

fn parse_expiry(attrs: &mut Attrs, scope: &TokenStream) -> Result<Option<Option<u64>>> {
    let flag = attrs.take("expiring")?;
    let ttl = attrs.take("ttl_secs")?;
    if flag.is_none() && ttl.is_none() {
        return Ok(None);
    }
    if !scope.to_string().contains("Home") {
        let span = flag
            .as_ref()
            .or(ttl.as_ref())
            .map_or_else(|| attrs.span(), crate::attr::Entry::span);
        return Err(Error::new(
            span,
            "`expiring` and `ttl_secs` apply only to `scope = home` keyed records",
        ));
    }
    if let Some(ref entry) = flag
        && !matches!(entry.value, crate::attr::Value::Flag)
    {
        return Err(Error::new(
            entry.span(),
            "write bare `expiring` (and optionally `ttl_secs = <seconds>`)",
        ));
    }
    let secs = match ttl {
        Some(entry) => {
            let secs: u64 = entry.int()?;
            if secs == 0 {
                return Err(Error::new(entry.span(), "`ttl_secs` must be positive"));
            }
            Some(secs)
        }
        None => None,
    };
    Ok(Some(secs))
}

/// Whether `access = "owned"` is given; `access = "branch_read"` is what a
/// record without the key has.
fn is_owned(attrs: &mut Attrs) -> Result<bool> {
    let Some(entry) = attrs.take("access")? else {
        return Ok(false);
    };
    match entry.str()?.as_str() {
        "owned" => Ok(true),
        "branch_read" => Ok(false),
        _ => Err(Error::new(
            entry.span(),
            "access is `\"branch_read\"` (a session holding `Read` on its branch reads it) or `\"owned\"` (only an action declaring `reads(..)` or `writes(..)` of it does)",
        )),
    }
}
