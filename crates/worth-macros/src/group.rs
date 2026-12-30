use crate::attr::{Attrs, Value};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !crate::fields::named_fields(&input, "group")?.is_empty() {
        return Err(Error::new(input.ident.span(), "a group is a unit struct"));
    }
    let name = attrs.name("group", "stock.wave")?;
    let entry = attrs.required("groups", "a group")?;
    attrs.finish("group, groups(Row by (Row::FIELD, ...))")?;
    let Value::Paths(parts) = entry.value else {
        return Err(Error::new(
            entry.span(),
            "expected groups(Row by (Row::FIELD, ...))",
        ));
    };
    let Some((row, fields)) = parts.split_first() else {
        return Err(Error::new(input.ident.span(), "missing row"));
    };
    let ty = input.ident;
    let owner = quote!(<#row as ::worth_query_decl::ClassChild>::Owner);
    let field_types = fields.iter().map(|field| {
        quote!(
            <#row as ::worth_query_decl::GroupField<{#field.group_position()}>>::Value
        )
    });
    Ok(quote! {
        #(const _: ::worth_query_decl::FieldRef<#row, <#row as ::worth_query_decl::GroupField<{#fields.group_position()}>>::Value, {#fields.position()}> = #fields;)*
        impl ::worth_query_decl::WorthGroup for #ty {
            type Row = #row;
            type Owner = #owner;
            type Key = (#(#field_types,)*);
            const NAME: &'static str = #name;
        }
        impl ::worth_query_decl::WorthSubject for #ty {
            type Input = #row;
            type Ref = ::worth_query_decl::GroupRef<Self>;
            const GROUP: ::core::option::Option<::worth_query_decl::GroupDecl> = ::core::option::Option::Some(::worth_query_decl::GroupDecl {
                name: #name, owner: <#owner as ::worth_query_decl::WorthEntity>::ENTITY, fields: &[#(#fields.group_position()),*]
            });
            fn bind(owner: ::worth_query_decl::EntityId, key: &[::worth_query_decl::Value]) -> ::core::result::Result<Self::Ref, ::worth_query_decl::Error> {
                ::core::result::Result::Ok(Self::of(::worth_query_decl::EntityRef::new(owner)?, ::worth_query_decl::GroupKey::from_values(key)?))
            }
        }
        impl #ty {
            pub fn of(owner: ::worth_query_decl::EntityRef<#owner>, key: <Self as ::worth_query_decl::WorthGroup>::Key) -> ::worth_query_decl::GroupRef<Self> {
                ::worth_query_decl::GroupRef::new(owner,key)
            }
        }
    })
}
