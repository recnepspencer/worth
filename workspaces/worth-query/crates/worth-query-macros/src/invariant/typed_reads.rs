//! Derive the rule's audience from typed entity, relation and column selectors.
use proc_macro2::TokenStream;
use quote::quote;
use syn::{meta::ParseNestedMeta, Expr, Type};

pub(super) fn parse(meta: &ParseNestedMeta<'_>) -> syn::Result<Vec<TokenStream>> {
    let decl = crate::facade_paths::declaration();
    let target = quote!(#decl::application_schema::ApplicationInvariantScopeTarget);
    let mut targets = Vec::new();
    meta.parse_nested_meta(|entry| {
        let content;
        syn::parenthesized!(content in entry.input);
        let item = match entry.path.get_ident().map(ToString::to_string).as_deref() {
            Some("entity") => {
                let entity: Type = content.parse()?;
                quote!(#target::entity::<#entity>())
            }
            Some("relation") => {
                let relation: Type = content.parse()?;
                quote!(#target::relation::<#relation>())
            }
            Some("column") => {
                let column: Expr = content.parse()?;
                quote!(#target::column(#column))
            }
            _ => {
                return Err(entry.error("expected entity(Type), relation(Type) or column(Selector)"))
            }
        };
        if !content.is_empty() {
            return Err(content.error("expected exactly one typed read capability"));
        }
        targets.push(item);
        Ok(())
    })?;
    Ok(targets)
}
