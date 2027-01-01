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
    let name = attrs.name("assembly.near")?;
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
    let mut inline = TokenStream::new();
    let detail = if let Some(entry) = attrs.take("sensitive_detail")? {
        let fields = entry.names()?;
        let set = quote::format_ident!("{}DetailReads", ident);
        let vis = &input.vis;
        inline = quote! {
            #[derive(::worth_query_decl::WorthReads)]
            #[worth(reads(#(#fields),*))]
            #vis struct #set;
        };
        quote!(#set)
    } else {
        attrs
            .take("detail")?
            .map(|entry| entry.path().cloned())
            .transpose()?
            .map_or_else(|| quote!(()), |set| quote!(#set))
    };
    let refusal = crate::producer::refusal(&mut attrs)?;
    let mut access = crate::reads::Permissions::witnessed();
    for field in &reads {
        access.field(field, 0);
    }
    let linked = access.linked_fields(&mut attrs)?;
    let grants = access.emit(ident)?;
    attrs.finish(
        "name, version, left = Index, right = Index, row, refusal, pad, reads(..), labels(..), detail = ReadSet, sensitive_detail(..), linked(..)",
    )?;
    Ok(quote! {
        #inline
        #grants
        const _: () = ::core::assert!(
            <#detail as ::worth_query_decl::lowering::WorthReadSet>::READS.len()
                == <#detail as ::worth_query_decl::lowering::WorthReadSet>::FIELDS.len(),
            "a pair's detail set declares reads(Row::FIELD) alone"
        );
        impl ::worth_query_decl::lowering::WitnessedProducer for #ident {
            const NAME: &'static str = #name;
            type Refusal = #refusal;
        }
        impl ::worth_query_decl::lowering::WorthPairProducer for #ident {
            const PAIRS: ::worth_query_decl::lowering::PairDecl = ::worth_query_decl::lowering::PairDecl::new::<Self>()
                .with_version(#version) #pad
                .reads(&[#(#reads.id()),*])
                .labels(&[#(#labels.id()),*])
                .detail_reads(<#detail as ::worth_query_decl::lowering::WorthReadSet>::FIELDS)
                .linked(&[#(#linked),*]);
            type Detail = ::worth_query_decl::lowering::WitnessFields<#detail>;
            type Left = <#left as ::worth_query_decl::lowering::WorthIndex>::On;
            type Right = <#right as ::worth_query_decl::lowering::WorthIndex>::On;
            type LeftIndex = #left;
            type RightIndex = #right;
            type Row = #row;
        }
    })
}
