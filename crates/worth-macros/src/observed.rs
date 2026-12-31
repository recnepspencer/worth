//! A channel's name doubles as its canonical payload namespace.
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::attr::Attrs;

fn positive(attrs: &mut Attrs, key: &str) -> Result<u64> {
    let entry = attrs
        .take(key)?
        .ok_or_else(|| Error::new(attrs.span(), format!("add `{key} = <positive integer>`")))?;
    let value = entry.int()?;
    if value == 0 {
        return Err(Error::new(
            entry.span(),
            format!("`{key}` must be positive"),
        ));
    }
    Ok(value)
}

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = input.ident.clone();
    if !input.generics.params.is_empty() {
        return Err(Error::new(
            ident.span(),
            "an observed channel needs a concrete payload type",
        ));
    }
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let name = attrs.name("cell.health")?;
    let entries = proc_macro2::Literal::u64_unsuffixed(positive(&mut attrs, "max_entries")?);
    let bytes = proc_macro2::Literal::u64_unsuffixed(positive(&mut attrs, "max_bytes")?);
    let stale = positive(&mut attrs, "stale_after_micros")?;
    attrs.finish("name, max_entries, max_bytes, stale_after_micros")?;
    let codec = crate::binary::emit_named(input, name.clone(), 1, false)?;
    Ok(quote! {
        #codec
        impl ::worth_query_decl::lowering::ReadableTarget for #ident {
            const TARGET_NAME: &'static str = #name;
        }
        impl ::worth_query_decl::lowering::WorthObservedChannel for #ident {
            const NAME: &'static str = #name;
            const MAX_ENTRIES: usize = #entries;
            const MAX_BYTES: usize = #bytes;
            const STALE_AFTER_MICROS: u64 = #stale;
        }
    })
}
