//! `#[worth(opaque(namespace = "..", layout = N, max_bytes = M))]`: a
//! namespaced byte payload held by a newtype over `Vec<u8>`, bounded to
//! `max_bytes` on both sides of the codec.

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Error, Fields, Result};

use crate::attr::Attrs;
use crate::codec::{impls, Codec};
use crate::fields::is_raw_bytes;

const KEYS: &str = "namespace = \"acme.payload\", layout = <version>, max_bytes = <bytes>";

pub(crate) fn emit(input: DeriveInput, mut attrs: Attrs) -> Result<TokenStream> {
    let namespace = attrs.name("namespace", "acme.payload")?;
    let layout: u16 = match attrs.take("layout")? {
        Some(entry) => entry.int()?,
        None => return Err(Error::new(attrs.span(), format!("write `opaque({KEYS})`"))),
    };
    let max_bytes: usize = match attrs.take("max_bytes")? {
        Some(entry) => entry.int()?,
        None => return Err(Error::new(attrs.span(), format!("write `opaque({KEYS})`"))),
    };
    let span = attrs.span();
    attrs.finish(KEYS)?;
    if layout == 0 || max_bytes == 0 {
        return Err(Error::new(
            span,
            "an opaque payload's `layout` and `max_bytes` are at least 1",
        ));
    }
    newtype(&input)?;
    let codec = Codec {
        fingerprint: quote! {{
            ::core::assert!(
                #max_bytes <= ::worth_query_decl::ColumnWriter::MAX_OPAQUE_BYTES,
                "an opaque payload's max_bytes leaves no room in a column for its wire tag and length; store large payloads in a BlobField"
            );
            ::worth_query_decl::TypeFingerprint::__derived_new(#namespace, #layout).__derived_opaque(#max_bytes)
        }},
        min_wire_bytes: quote!(4),
        encode: quote!(out.write_opaque(&self.0, #max_bytes)?;),
        decode: quote!(::core::result::Result::Ok(Self(input.read_opaque(#max_bytes)?))),
        historical: TokenStream::new(),
    };
    Ok(impls(input, codec, false))
}

/// Refuses anything but a non-generic `struct Name(Vec<u8>);`.
fn newtype(input: &DeriveInput) -> Result<()> {
    let refusal = || {
        Error::new(
            input.ident.span(),
            "`opaque` declares a newtype over raw bytes: write `pub struct Payload(pub Vec<u8>);`",
        )
    };
    if !input.generics.params.is_empty() {
        return Err(Error::new(
            input.generics.span(),
            "an opaque payload is a concrete type; remove the generic parameters",
        ));
    }
    let Data::Struct(data) = &input.data else {
        return Err(refusal());
    };
    let Fields::Unnamed(fields) = &data.fields else {
        return Err(refusal());
    };
    match fields.unnamed.first() {
        Some(field) if fields.unnamed.len() == 1 && is_raw_bytes(&field.ty) => {
            crate::attr::refuse_on(&field.attrs, "an opaque payload's bytes")
        }
        _ => Err(refusal()),
    }
}
