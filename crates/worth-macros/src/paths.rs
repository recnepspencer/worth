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
    let name = attrs.name("assembly.place")?;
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
    let probes = attrs.optional_names("probes")?;
    let refusal = crate::producer::refusal(&mut attrs)?;
    let mut access = crate::reads::Permissions::witnessed();
    for field in &reads {
        access.field(field, 0);
    }
    let linked = access.linked_fields(&mut attrs)?;
    for index in &probes {
        access.push(quote!(#index,5),quote!(::worth_query_decl::lowering::Read::Probes(&<#index as ::worth_query_decl::lowering::WorthIndex>::INDEX)));
    }
    let grants = access.emit(ident)?;
    attrs.finish(
        "name, version, root, start, steps, inward, row, refusal, max_depth, reads(..), probes(..), labels(..), linked(..)",
    )?;
    Ok(quote! {
        #grants
        impl ::worth_query_decl::lowering::WitnessedProducer for #ident {
            const NAME: &'static str = #name;
            type Refusal = #refusal;
        }
        impl ::worth_query_decl::lowering::WorthPathProducer for #ident {
            const PATHS: ::worth_query_decl::lowering::PathDecl = ::worth_query_decl::lowering::PathDecl::new::<Self,#inward,_>(#start,#depth)
                .with_version(#version).reads(&[#(#reads.id()),*])
                .probes(&[#(<#probes as ::worth_query_decl::lowering::WorthIndex>::INDEX),*]).labels(&[#(#labels.id()),*]).linked(&[#(#linked),*]);
            type Root = #root;
            type Step = <#inward as ::worth_query_decl::lowering::WorthRelation>::From;
            type Container = <#inward as ::worth_query_decl::lowering::WorthRelation>::To;
            type Steps = #steps;
            type Row = #row;
        }
    })
}
