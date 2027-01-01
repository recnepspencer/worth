//! `#[view(...)]`: a typed subset of one entity's fields,
//! read by its aspects alone. Each projected field names the entity's field
//! of the same name, either as T or Disclosed<T>.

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
    let codec = if attrs.has("name") {
        crate::binary::projection_codec(&input, attrs.name("acme.projection")?, attrs.version()?)?
    } else {
        TokenStream::new()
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
            impl ::worth_query_decl::lowering::SelectedField<#ty,<#of as ::worth_query_decl::lowering::GroupField<{#of::#handle.position()}>>::Marker> for #ident {
                fn selected(&self,_: ::worth_query_decl::lowering::FieldRef<#of,#ty,<#of as ::worth_query_decl::lowering::GroupField<{#of::#handle.position()}>>::Marker>)->&#ty{ &self.#name }
            }
        });
        positions.push(quote_spanned! {ty.span()=> #of::#handle.index() });
        reads.push(quote! {
            #name: <#ty as ::worth_query_decl::lowering::ProjectionField<
                <#of as ::worth_query_decl::lowering::GroupField<{#of::#handle.position()}>>::Value
            >>::project(slots.get(#at).and_then(::core::option::Option::as_ref), #persisted)?
        });
    }
    Ok(quote! {
        #codec #(#keys)*
        impl ::worth_query_decl::lowering::RowSelection for #ident {
            type Of = #of;
            const FIELDS: &'static [usize] = &[#(#positions),*];
            fn from_slots(
                slots: &[::core::option::Option<::worth_query_decl::lowering::DisclosedField>],
            ) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                ::core::result::Result::Ok(Self { #(#reads),* })
            }
        }
    })
}
