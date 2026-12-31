//! Question identity is independent of read permissions.
use crate::attr::Attrs;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let about = if let Some(subject) = attrs.take("subject")? {
        let field = subject.path()?.get_ident().ok_or_else(|| {
            Error::new(
                subject.span(),
                "subject must name one EntityRef field of the question",
            )
        })?;
        quote! {
            fn about(&self) -> ::core::option::Option<::worth_query_decl::EntityId> {
                ::core::option::Option::Some(::worth_query_decl::EntityRef::id(self.#field))
            }
        }
    } else {
        quote!()
    };
    // Shared with the binary codec derive.
    attrs.take("name")?;
    attrs.take("version")?;
    attrs.flag("structural")?;
    attrs.finish("name, version, structural, subject")?;
    Ok(quote! { impl ::worth_query_decl::lowering::WorthQuestion for #ident { #about } })
}
