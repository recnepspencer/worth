//! Bind projections to the schema's placed field handles, including their owners.
use crate::attr::Attrs;
use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{DeriveInput, Error, Path, Result};

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ty = &input.ident;
    if !crate::fields::named_fields(&input, "fold")?.is_empty() {
        return Err(Error::new(ty.span(), "a fold is a unit struct"));
    }
    let mut attrs = Attrs::parse(&input.attrs, ty.span())?;
    let name = attrs.name("stock.kit_mass")?;
    let version = attrs.version()?;
    let along = attrs.required("along", "a fold")?.path()?.clone();
    let summary = attrs.required("summary", "a fold")?.path()?.clone();
    let node = attrs.required("node", "a fold")?.names()?;
    let edge = attrs
        .take("edge")?
        .map(|e| e.names())
        .transpose()?
        .unwrap_or_default();
    let releases = attrs.take("releases")?;
    let withheld = attrs.take("withheld_targets")?;
    let custom_law = attrs.flag("custom_law")?;
    attrs.finish(
        "name, version, along, node(..), edge(..), summary, withheld_targets, releases, custom_law",
    )?;
    if releases.is_some() && withheld.is_some() {
        return Err(Error::new(
            ty.span(),
            "releases and withheld_targets are mutually exclusive",
        ));
    }
    let (audience, mode) = match releases.or(withheld) {
        Some(entry) => {
            let reason = entry.str()?;
            if reason.trim().is_empty() {
                return Err(Error::new(
                    entry.span(),
                    "fold disclosure needs a nonempty reason",
                ));
            }
            if entry.key() == "releases" {
                (quote!(ReleasedFold), quote!(Releases { reason: #reason }))
            } else {
                (
                    quote!(ReaderFold),
                    quote!(WithheldTargets { reason: #reason }),
                )
            }
        }
        None => (quote!(ReaderFold), quote!(Default)),
    };
    let node_ty = format_ident!("{ty}Node");
    let edge_ty = format_ident!("{ty}Edge");
    let subject = quote!(<#along as ::worth_query_decl::lowering::WorthRelation>::From);
    let (nodes, read_node, node_names) = projection(&input.vis, &node_ty, subject, &node)?;
    let (edges, read_edge, _) = projection(&input.vis, &edge_ty, quote!(#along), &edge)?;
    let node_inputs = inputs(&node);
    let edge_inputs = inputs(&edge);
    let auto_law = if let [single] = node_names.as_slice()
        && !custom_law
        && edge.is_empty()
    {
        quote! {
            impl ::worth_query_decl::lowering::FoldLaw for #ty {
                fn node(n: #node_ty) -> Self::Summary {
                    <Self::Summary as ::worth_query_decl::lowering::ReductionLeaf<_>>::leaf(n.#single)
                }
            }
        }
    } else {
        TokenStream::new()
    };
    Ok(quote! {
        #nodes
        #edges
        impl ::worth_query_decl::lowering::FoldTypes for #ty {
            type Node = #node_ty;
            type Edge = #edge_ty;
            type Summary = #summary;
        }
        impl ::worth_query_decl::lowering::FoldDisclosure for #ty {
            const MODE: ::worth_query_decl::lowering::FoldMode = ::worth_query_decl::lowering::FoldMode::#mode;
        }
        #auto_law
        impl ::worth_query_decl::lowering::WorthFold for #ty {
            type Along = #along;
            type Audience = ::worth_query_decl::lowering::#audience;
            const FOLD: ::worth_query_decl::lowering::FoldDecl = ::worth_query_decl::lowering::FoldDecl::new::<Self>(
                #name, #version, &[#(#node_inputs),*], &[#(#edge_inputs),*]);
            fn project_node(values: &[::worth_query_decl::lowering::Value]) -> ::core::result::Result<Self::Node, ::worth_query_decl::Error> { #read_node }
            fn project_edge(values: &[::worth_query_decl::lowering::Value]) -> ::core::result::Result<Self::Edge, ::worth_query_decl::Error> { #read_edge }
        }
        const _: ::worth_query_decl::lowering::FoldDecl = <#ty as ::worth_query_decl::lowering::WorthFold>::FOLD;
    })
}

/// Each field's position, refused at the field itself when a fold cannot
/// read it.
fn inputs(fields: &[Path]) -> Vec<TokenStream> {
    fields
        .iter()
        .map(|field| quote_spanned!(field.span()=> #field.fold_input()))
        .collect()
}

fn projection(
    vis: &syn::Visibility,
    ty: &syn::Ident,
    row: TokenStream,
    fields: &[Path],
) -> Result<(TokenStream, TokenStream, Vec<syn::Ident>)> {
    let mut names = Vec::new();
    let mut types = Vec::new();
    for path in fields {
        let field = &path
            .segments
            .last()
            .ok_or_else(|| Error::new(ty.span(), "missing field"))?
            .ident;
        names.push(format_ident!("{}", field.to_string().to_lowercase()));
        types.push(
            quote!(<#row as ::worth_query_decl::lowering::GroupField<{#path.position()}>>::Value),
        );
    }
    let decls = quote! {
        #(const _: ::worth_query_decl::lowering::FieldRef<#row, #types, {#fields.position()}> = #fields;)*
        #vis struct #ty { #(pub #names: #types,)* }
    };
    let read = quote! {
        let [#(#names),*] = values else {
            return ::core::result::Result::Err(::worth_query_decl::Error::InvalidDeclaration { item: "fold".into(), reason: "wrong projection width".into() });
        };
        ::core::result::Result::Ok(#ty { #(#names: <#types as ::worth_query_decl::lowering::FieldType>::read_slot((#names.kind() == <#types as ::worth_query_decl::lowering::FieldType>::SHAPE.kind()).then_some(#names),#fields.name())?,)* })
    };
    Ok((decls, read, names))
}
