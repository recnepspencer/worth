//! Emit both the type-level table and its executable manifest.
use crate::{attr::Attrs, program};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Ident, Result};

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let mut set = Permissions::default();
    for field in attrs.optional_names("reads")? {
        let mut row = field.clone();
        row.segments.pop();
        row.segments.pop_punct();
        set.push(
            quote!(#row, 0, {#field.position()}),
            quote!(::worth_query_decl::Read::Field(#field.id())),
        );
    }
    attrs.finish("reads(..)")?;
    set.emit(ident)
}

#[derive(Default)]
pub(crate) struct Permissions {
    slots: Vec<TokenStream>,
    reads: Vec<TokenStream>,
}

impl Permissions {
    pub(crate) fn push(&mut self, slot: TokenStream, read: TokenStream) {
        self.slots.push(quote!(::worth_query_decl::ReadSlot<#slot>));
        self.reads.push(read);
    }
    pub(crate) fn emit(self, ident: &Ident) -> Result<TokenStream> {
        let positions = self
            .slots
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let position = program::position(i);
                quote! {impl ::worth_query_decl::ReadAt<#slot> for #ident { type At = #position; }}
            })
            .collect::<TokenStream>();
        let table = program::table(self.slots, ident.span())?;
        let reads = self.reads;
        Ok(quote! {
            #positions
            impl ::worth_query_decl::WorthReadSet for #ident {
                type Permissions = #table;
                const READS: &'static [::worth_query_decl::Read] = &[#(#reads),*];
            }
        })
    }
}
