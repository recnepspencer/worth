//! A path producer: a root, the index of its steps and the relation inward.
use crate::attr::Attrs;
use crate::fields::named_fields;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

/// Both step and container are fixed by the inward relation.
pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    if !named_fields(&input, "path producer")?.is_empty() {
        return Err(Error::new(ident.span(), "a path producer is a unit struct"));
    }
    let name = attrs.name("paths", "assembly.place")?;
    let version = attrs.version()?;
    let mut required = |key| attrs.required(key, "a path producer");
    let root = required("root")?.path()?.clone();
    let start = required("start")?.path()?.clone();
    let steps = required("steps")?.path()?.clone();
    let inward = required("inward")?.path()?.clone();
    let row = required("row")?.path()?.clone();
    let depth = required("max_depth")?.int::<u16>()?;
    let reads = attrs.optional_names("reads")?;
    let labels = attrs.optional_names("labels")?;
    let linked = attrs.linked(false)?;
    attrs.finish(
        "paths, version, root, start, steps, inward, row, max_depth, reads(..), labels(..), linked(..)",
    )?;
    Ok(quote! {
        impl ::worth_query_decl::WorthPathProducer for #ident {
            const NAME: &'static str = #name;
            const PATHS: ::worth_query_decl::PathDecl = ::worth_query_decl::PathDecl::new::<Self,#inward,_>(#start,#depth)
                .with_version(#version).reads(&[#(#reads.id()),*])
                .labels(&[#(#labels.id()),*]).linked(&[#(#linked),*]);
            type Root = #root;
            type Step = <#inward as ::worth_query_decl::WorthRelation>::From;
            type Container = <#inward as ::worth_query_decl::WorthRelation>::To;
            type Steps = #steps;
            type Row = #row;
        }
    })
}
