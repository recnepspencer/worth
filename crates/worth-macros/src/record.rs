//! `#[derive(WorthRecord)]`: an aspect of an entity, or a keyed record.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::attr::Attrs;
use crate::field_index;
use crate::fields::{emit_row, named_fields, position};
use crate::schema::row_scope;

const KEYS: &str = "record, version, aspect_of, scope, key(..), access";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let mut fields = named_fields(&input, "record")?;
    let name = attrs.name("record", "acme.account.frozen")?;
    let version = attrs.version()?;
    let ident = &input.ident;
    let indexes = field_index::take(&name, &mut fields, false)?.builder();
    let row = emit_row(ident, &name, version, &mut fields, false)?;
    let mut owned = false;
    let (placement, aspect) = match attrs.take("aspect_of")? {
        Some(entry) => {
            for extra in ["scope", "key", "access"] {
                if let Some(extra) = attrs.take(extra)? {
                    return Err(Error::new(
                        extra.span(),
                        format!("an aspect lives in its entity's row and scope; remove `{}`, or drop `aspect_of` for a keyed record", extra.key()),
                    ));
                }
            }
            let of = entry.path()?;
            (
                quote!(aspect(NAME, VERSION, <#of as ::worth_query_decl::WorthRow>::ROW_NAME)),
                quote!(impl ::worth_query_decl::WorthAspect for #ident { type Of = #of; }),
            )
        }
        None => {
            let scope = row_scope(&mut attrs, "home")?;
            owned = is_owned(&mut attrs)?;
            let key = attrs.take("key")?.ok_or_else(|| {
                Error::new(attrs.span(), "a keyed record names its key: add `key(field, ...)`, or `aspect_of = Entity` for an aspect")
            })?;
            let indexes = key
                .names()?
                .iter()
                .map(|name| position(&fields, name))
                .collect::<Result<Vec<_>>>()?;
            (
                quote!(keyed(NAME, VERSION, #scope, &[#(#indexes),*])),
                TokenStream::new(),
            )
        }
    };
    attrs.finish(KEYS)?;
    let (access, narrowed) = match owned {
        true => (quote!(Owned), quote!(.owned())),
        false => (quote!(BranchRead), TokenStream::new()),
    };
    Ok(quote! {
        #row
        impl ::worth_query_decl::WorthRecord for #ident {
            const RECORD: ::worth_query_decl::RecordDecl = {
                const NAME: &str = <#ident as ::worth_query_decl::WorthRow>::ROW_NAME;
                const VERSION: u16 = <#ident as ::worth_query_decl::WorthRow>::VERSION;
                ::worth_query_decl::RecordDecl::#placement
                    .fields(<#ident as ::worth_query_decl::WorthRow>::FIELDS)
                    #narrowed
                    #indexes
            };
            type Access = ::worth_query_decl::#access;
        }
        #aspect
    })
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
