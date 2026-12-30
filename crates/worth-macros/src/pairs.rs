//! A pair producer: two joined indexes, the row and its clearance pad.
use crate::attr::Attrs;
use crate::fields::named_fields;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

/// Each end is the row its index is over.
pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    if !named_fields(&input, "pair producer")?.is_empty() {
        return Err(Error::new(ident.span(), "a pair producer is a unit struct"));
    }
    let name = attrs.name("pairs", "assembly.near")?;
    let version = attrs
        .take("version")?
        .map_or(Ok(1u32), |entry| entry.int())?;
    let mut required = |key| attrs.required(key, "a pair producer");
    let left = required("left")?.path()?.clone();
    let right = required("right")?.path()?.clone();
    let row = required("row")?.path()?.clone();
    let pad = attrs
        .take("pad")?
        .map(|entry| entry.float())
        .transpose()?
        .map(|pad| quote!(.padded(#pad)));
    let reads = attrs.optional_names("reads")?;
    let labels = attrs.optional_names("labels")?;
    let detail = attrs.optional_names("detail_reads")?;
    let linked = attrs.linked(false)?;
    attrs.finish(
        "pairs, version, left = Index, right = Index, row, pad, reads(..), labels(..), detail_reads(..), labels(..), linked(..)",
    )?;
    Ok(quote! {
        impl ::worth_query_decl::WorthPairProducer for #ident {
            const NAME: &'static str = #name;
            const PAIRS: ::worth_query_decl::PairDecl = ::worth_query_decl::PairDecl::new::<Self>()
                .with_version(#version) #pad
                .reads(&[#(#reads.id()),*])
                .labels(&[#(#labels.id()),*])
                .detail_reads(&[#(#detail.id()),*])
                .linked(&[#(#linked),*]);
            type Left = <#left as ::worth_query_decl::WorthIndex>::On;
            type Right = <#right as ::worth_query_decl::WorthIndex>::On;
            type LeftIndex = #left;
            type RightIndex = #right;
            type Row = #row;
        }
    })
}
