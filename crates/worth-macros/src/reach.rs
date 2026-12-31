//! A typed union of authored precedence relations.
use crate::{attr::Attrs, fields::named_fields};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    if !named_fields(&input, "reach")?.is_empty() {
        return Err(Error::new(ident.span(), "a reach is a unit struct"));
    }
    let name = attrs.name("stock.pick_order")?;
    let over = attrs.required("over", "a reach")?.path()?.clone();
    let along = attrs.required("along", "a reach")?.names()?;
    let rows = attrs.required("rows", "a reach")?.int::<usize>()?;
    let edges = attrs.required("edges", "a reach")?.int::<usize>()?;
    let depth = attrs
        .take("depth")?
        .map(|d| d.int::<usize>())
        .transpose()?
        .unwrap_or(rows);
    attrs.finish("name, over, along(..), rows, edges, depth")?;
    if along.is_empty() || rows == 0 {
        return Err(Error::new(
            ident.span(),
            "a reach needs at least one relation and room for the root",
        ));
    }
    Ok(quote! {
        impl ::worth_query_decl::lowering::WorthReach for #ident {
            type Over = #over;
            const REACH: ::worth_query_decl::lowering::ReachDecl = {
                const fn edge<R: ::worth_query_decl::lowering::WorthRelation<From = #over, To = #over>>() -> ::worth_query_decl::lowering::RelationDecl {
                    R::RELATION
                }
                ::worth_query_decl::lowering::ReachDecl::new::<Self>(#name, &[#(edge::<#along>()),*], #depth, #rows, #edges)
            };
        }
    })
}
