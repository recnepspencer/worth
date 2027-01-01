use crate::attr::{Attrs, Value};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !crate::fields::named_fields(&input, "group")?.is_empty() {
        return Err(Error::new(input.ident.span(), "a group is a unit struct"));
    }
    let name = attrs.name("stock.wave")?;
    let entry = attrs.required("groups", "a group")?;
    attrs.finish("name, groups(Row by (Row::FIELD, ...))")?;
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
    let owner = quote!(<#row as ::worth_query_decl::lowering::ClassChild>::Owner);
    let field_types = fields.iter().map(|field| {
        quote!(
            <#row as ::worth_query_decl::lowering::GroupField<{#field.group_position()}>>::Value
        )
    });
    Ok(quote! {
        #(const _: ::worth_query_decl::lowering::FieldRef<#row, <#row as ::worth_query_decl::lowering::GroupField<{#fields.group_position()}>>::Value, {#fields.position()}> = #fields;)*
        impl ::worth_query_decl::lowering::WorthGroup for #ty {
            type Row = #row;
            const VIA: u16 = <#row as ::worth_query_decl::lowering::ClassChild>::VIA;
            type Owner = #owner;
            type Key = (#(#field_types,)*);
            const NAME: &'static str = #name;
        }
        impl ::worth_query_decl::lowering::WorthSubject for #ty {
            type Input = #row;
            type Ref = ::worth_query_decl::lowering::GroupRef<Self>;
            const GROUP: ::core::option::Option<::worth_query_decl::lowering::GroupDecl> = ::core::option::Option::Some(::worth_query_decl::lowering::GroupDecl {
                name: #name, owner: <#owner as ::worth_query_decl::lowering::WorthEntity>::ENTITY, fields: &[#(#fields.group_position()),*], components: ::core::option::Option::None
            });
            fn bind(owner: ::worth_query_decl::EntityId, key: &[::worth_query_decl::lowering::Value]) -> ::core::result::Result<Self::Ref, ::worth_query_decl::Error> {
                ::core::result::Result::Ok(::worth_query_decl::lowering::GroupRef::new(::worth_query_decl::EntityRef::new(owner)?, ::worth_query_decl::lowering::GroupKey::from_values(key)?))
            }
        }
    })
}

fn flag(row: &syn::Path, field: Option<&syn::Path>) -> TokenStream {
    match field {
        None => quote!(::core::option::Option::None),
        Some(field) => quote!({
            let field: ::worth_query_decl::lowering::FieldRef<#row, bool> = #field.unplaced();
            ::core::option::Option::Some(field.position())
        }),
    }
}

pub(crate) fn components(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !crate::fields::named_fields(&input, "components")?.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "components require a unit struct",
        ));
    }
    let name = attrs.name("stock.zone")?;
    let of = attrs.required("of", "components")?;
    let row = of.path()?;
    let prescribed = attrs.take("prescribed")?;
    let prescribed = flag(
        row,
        prescribed
            .as_ref()
            .map(crate::attr::Entry::path)
            .transpose()?,
    );
    let joined = attrs.required("joined_by", "components")?;
    attrs.finish("name, of, joined_by, prescribed")?;
    let mut joins = Vec::new();
    for entry in joined.list("joined_by(Relation, Link(Link::A, Link::B, Link::ACTIVE))")? {
        let ty = &entry.path;
        joins.push(if matches!(entry.value, Value::Flag) {
            quote!(::worth_query_decl::lowering::ComponentJoin::relation::<#row, #ty>())
        } else {
            let fields = entry.names()?;
            let [from, to, rest @ ..] = fields.as_slice() else {
                return Err(Error::new(entry.span(), "a link row requires two endpoint fields"));
            };
            if rest.len() > 1 {
                return Err(Error::new(entry.span(), "expected two endpoints and optional participation flag"));
            }
            let active = flag(ty, rest.first());
            quote!(::worth_query_decl::lowering::ComponentJoin::link::<#row,#ty,_,_>(#from.unplaced(), #to.unplaced(), #active))
        });
    }
    let ty = input.ident;
    let owner = quote!(<#row as ::worth_query_decl::lowering::ClassChild>::Owner);
    Ok(quote! {
        impl ::worth_query_decl::lowering::WorthComponents for #ty {
            type Member = #row;
            type Owner = #owner;
            const NAME: &'static str = #name;
        }
        impl ::worth_query_decl::lowering::WorthSubject for #ty {
            type Input = #row;
            type Ref = ::worth_query_decl::lowering::ComponentRef<Self>;
            const GROUP: ::core::option::Option<::worth_query_decl::lowering::GroupDecl> = ::core::option::Option::Some(::worth_query_decl::lowering::GroupDecl {
                name: #name, owner: <#owner as ::worth_query_decl::lowering::WorthEntity>::ENTITY, fields: &[],
                components: ::core::option::Option::Some(::worth_query_decl::lowering::ComponentDecl {
                    prescribed: #prescribed, joins: &[#(#joins),*],
                }),
            });
            fn bind(owner: ::worth_query_decl::EntityId, key: &[::worth_query_decl::lowering::Value]) -> ::core::result::Result<Self::Ref, ::worth_query_decl::Error> {
                ::worth_query_decl::lowering::ComponentRef::bind(owner, key)
            }
        }
        const _: ::core::option::Option<::worth_query_decl::lowering::GroupDecl> = <#ty as ::worth_query_decl::lowering::WorthSubject>::GROUP;
    })
}
