//! Derive owned heap backing from the value's active fields.
use crate::facade_paths::host;
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{parse_quote, Data, DeriveInput, Fields};

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let host = host();
    let footprint = quote!(#host::primary_graph::MemoFootprint);
    let mut generics = input.generics.clone();
    for parameter in generics.type_params_mut() {
        parameter.bounds.push(parse_quote!(#footprint));
    }
    let (parameters, arguments, constraints) = generics.split_for_impl();
    let name = &input.ident;
    let body = match &input.data {
        Data::Struct(data) => {
            let fields = data.fields.members().map(|member| quote!(&self.#member));
            sum(&footprint, fields)
        }
        Data::Enum(data) if data.variants.is_empty() => quote!(match *self {}),
        Data::Enum(data) => {
            let arms = data.variants.iter().map(|variant| {
                let name = &variant.ident;
                let bindings = variant
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(index, _)| {
                        format_ident!("__worth_field_{index}", span = Span::mixed_site())
                    })
                    .collect::<Vec<_>>();
                let pattern = match &variant.fields {
                    Fields::Unit => quote!(Self::#name),
                    Fields::Unnamed(_) => quote!(Self::#name(#(#bindings),*)),
                    Fields::Named(_) => {
                        let fields = variant.fields.members();
                        quote!(Self::#name { #(#fields: #bindings),* })
                    }
                };
                let bytes = sum(&footprint, bindings.iter().map(|binding| quote!(#binding)));
                quote!(#pattern => #bytes)
            });
            quote!(match self { #(#arms),* })
        }
        Data::Union(data) => {
            return Err(syn::Error::new_spanned(
                data.union_token,
                "MemoFootprint can only be derived for structs and enums",
            ));
        }
    };
    Ok(quote! {
        impl #parameters #footprint for #name #arguments #constraints {
            fn owned_retained_bytes(&self) -> usize {
                #body
            }
        }
    })
}

fn sum(footprint: &TokenStream, fields: impl Iterator<Item = TokenStream>) -> TokenStream {
    quote!(0usize #(.saturating_add(#footprint::owned_retained_bytes(#fields)))*)
}
