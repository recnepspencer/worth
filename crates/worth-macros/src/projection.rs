//! `#[view(...)]`: a typed subset of one entity's fields,
//! read by its aspects alone. Each projected field names the entity's field
//! of the same name, and must declare that field's own type: a mismatch
//! does not compile.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{DeriveInput, Result};

use crate::attr::Attrs;
use crate::fields::{constant, named_fields, persisted};

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let fields = named_fields(&input, "projection")?;
    let of = match attrs.take("of")? {
        Some(entry) => entry.path()?.clone(),
        None => {
            return Err(syn::Error::new(
                input.ident.span(),
                "a projection names its entity: #[worth(of = Account)]",
            ))
        }
    };
    attrs.finish("of = Entity")?;
    let ident = &input.ident;
    let mut keys = Vec::new();
    let mut positions = Vec::new();
    let mut reads = Vec::new();
    for (at, field) in fields.iter().enumerate() {
        let (name, ty, handle) = (&field.ident, &field.ty, constant(&field.ident));
        let persisted = persisted(&field.ident);
        keys.push(quote! {
            impl ::worth_query_decl::lowering::SelectedField<#ty,{#of::#handle.position()}> for #ident {
                fn selected(&self,_: ::worth_query_decl::lowering::FieldRef<#of,#ty,{#of::#handle.position()}>)->&#ty{ &self.#name }
            }
        });
        positions.push(quote_spanned! {ty.span()=>
            {
                const HANDLE: ::worth_query_decl::lowering::FieldRef<#of, #ty, { #of::#handle.position() }> =
                    #of::#handle;
                HANDLE.index()
            }
        });
        reads.push(quote! {
            #name: <#ty as ::worth_query_decl::lowering::FieldType>::read_slot(
                slots.get(#at).and_then(::core::option::Option::as_ref),
                #persisted,
            )?
        });
    }
    Ok(quote! {
        #(#keys)*
        impl ::worth_query_decl::lowering::RowSelection for #ident {
            type Of = #of;
            const FIELDS: &'static [usize] = &[#(#positions),*];
            fn from_slots(
                slots: &[::core::option::Option<::worth_query_decl::lowering::Value>],
            ) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                ::core::result::Result::Ok(Self { #(#reads),* })
            }
        }
    })
}
