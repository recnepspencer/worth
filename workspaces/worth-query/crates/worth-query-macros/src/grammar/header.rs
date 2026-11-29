//! One derive header preserves Rust's distinct declaration and impl generics.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Generics, Ident, ImplGenerics, TypeGenerics, Visibility, WhereClause};

pub(crate) struct Header<'a> {
    pub(crate) ident: &'a Ident,
    pub(crate) visibility: &'a Visibility,
    pub(crate) generics: &'a Generics,
}

impl<'a> Header<'a> {
    pub(crate) fn new(input: &'a DeriveInput) -> Self {
        Self {
            ident: &input.ident,
            visibility: &input.vis,
            generics: &input.generics,
        }
    }

    /// A generated companion carries the author's exact generic arguments.
    pub(crate) fn companion(&self, name: &Ident) -> TokenStream {
        let (parameters, arguments, constraints) = self.split();
        let (vis, principal) = (self.visibility, self.ident);
        if self.generics.params.is_empty() {
            quote!(#vis struct #name;)
        } else {
            quote!(
                #vis struct #name #parameters
                    (::core::marker::PhantomData<fn() -> #principal #arguments>) #constraints;
            )
        }
    }

    pub(crate) fn split(&self) -> (ImplGenerics<'a>, TypeGenerics<'a>, Option<&'a WhereClause>) {
        self.generics.split_for_impl()
    }
}
