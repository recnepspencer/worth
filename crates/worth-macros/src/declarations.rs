//! Struct declarations share the same attribute grammar as row fields.
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Result};

pub(crate) fn declare(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
    entry: Option<&str>,
    lower: impl FnOnce(DeriveInput) -> Result<TokenStream>,
) -> Result<TokenStream> {
    let args = TokenStream::from(attr);
    let mut input: DeriveInput = syn::parse(item)?;
    input.attrs.push(syn::parse_quote!(#[worth(#args)]));
    let implementation = lower(input.clone())?;
    input.attrs.retain(|a| !a.path().is_ident("worth"));
    if let Data::Struct(data) = &mut input.data {
        for field in &mut data.fields {
            field.attrs.retain(|a| !a.path().is_ident("worth"));
        }
    }
    let ident = &input.ident;
    let declaration = entry.map(|kind| {
        let kind = syn::Ident::new(kind, ident.span());
        let value = if kind == "Query" {
            quote!(<Self as ::worth_query_decl::lowering::PageSpec>::QUERY)
        } else {
            quote!(<Self as ::worth_query_decl::lowering::WorthProducer>::PRODUCER)
        };
        quote! {
            impl ::worth_query_decl::__macro::WorthDeclaration for #ident {
                type Kind = ::worth_query_decl::lowering::#kind;
                type Binding = ::worth_query_decl::__macro::ManualBound;
                const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                    ::worth_query_decl::__macro::ProgramEntry::#kind(#value);
            }
        }
    });
    Ok(quote!(#input #implementation #declaration))
}
