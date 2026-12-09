//! `#[derive(WorthAction)]`: a typed write and the rows it may touch.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::attr::Attrs;
use crate::fields::{emit_row, named_fields};

const KEYS: &str = "action, version, writes(..)";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let mut fields = named_fields(&input, "action")?;
    let name = attrs.name("action", "acme.open_account")?;
    let version = attrs.version()?;
    let writes = match attrs.take("writes")? {
        Some(entry) => entry.names()?,
        None => {
            return Err(Error::new(
                attrs.span(),
                "an action declares the rows it may write: add `writes(Entity, ...)`; each written row is authorized by the program's BranchAuthorization",
            ))
        }
    };
    attrs.finish(KEYS)?;
    let ident = &input.ident;
    let row = emit_row(ident, &name, version, &mut fields)?;
    Ok(quote! {
        #row
        impl ::worth_query_decl::WorthAction for #ident {
            const ACTION: ::worth_query_decl::ActionDecl = ::worth_query_decl::ActionDecl::new(
                <Self as ::worth_query_decl::WorthRow>::NAME,
                <Self as ::worth_query_decl::WorthRow>::VERSION,
            )
            .fields(<Self as ::worth_query_decl::WorthRow>::FIELDS)
            .writes(&[#(<#writes as ::worth_query_decl::WorthRow>::NAME),*]);
        }
    })
}
