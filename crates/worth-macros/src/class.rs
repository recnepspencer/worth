//! `#[worth(disclosed_with = Owner, via = field)]`: the entity's rows are
//! disclosed exactly with the `Owner` row their `via` field names. `via`
//! may be left out when exactly one field is an `EntityRef<Owner>`; the
//! emitted check refuses, at compile time, an owner that is not a declared
//! type and a `via` field of any other type.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, GenericArgument, Ident, PathArguments, Result, Type};

use crate::attr::Attrs;
use crate::fields::{constant, position, Field};

/// The `EntityDecl` call declaring the class, and the compile-time check
/// of its `via` field; empty when the entity declares no owner.
pub(crate) fn disclosed_with(
    ident: &Ident,
    attrs: &mut Attrs,
    fields: &[Field],
) -> Result<(TokenStream, TokenStream)> {
    let via = attrs.take("via")?;
    let Some(entry) = attrs.take("disclosed_with")? else {
        return match via {
            Some(via) => Err(Error::new(
                via.span(),
                "`via` names the field of a co-disclosed row's owner; add `disclosed_with = Owner`",
            )),
            None => Ok((TokenStream::new(), TokenStream::new())),
        };
    };
    let owner = entry.path()?;
    let index = match &via {
        Some(via) => position(fields, via.path()?)?,
        None => {
            let named = quote!(#owner).to_string();
            let mut referring =
                (fields.iter().enumerate()).filter(|(_, field)| refers_to(&field.ty, &named));
            match (referring.next(), referring.next()) {
                (Some((index, field)), None) => {
                    crate::fields::declared_index(index, field.ident.span())?
                }
                _ => {
                    return Err(Error::new(
                        entry.span(),
                        format!("name the field holding the owner: add `via = field`, a field of type `EntityRef<{named}>`"),
                    ))
                }
            }
        }
    };
    let field = fields
        .get(usize::from(index))
        .map(|field| constant(&field.ident));
    let call = quote! {
        .disclosed_with(
            <#owner as ::worth_query_decl::lowering::WorthRow>::ROW_NAME,
            <#owner as ::worth_query_decl::lowering::WorthEntity>::ENTITY.table(),
            #index,
        )
    };
    let check = quote! {
        impl ::worth_query_decl::lowering::ClassChild for #ident {
            type Owner = #owner;
            const VIA: u16 = #index;
        }
        const _: ::worth_query_decl::lowering::FieldRef<#ident, ::worth_query_decl::EntityRef<#owner>> =
            #ident::#field.unplaced();
    };
    Ok((call, check))
}

/// Whether `ty` is written `EntityRef<Owner>` for `owner`'s tokens.
pub(crate) fn refers_to(ty: &Type, owner: &str) -> bool {
    let Type::Path(path) = ty else {
        return false;
    };
    let Some(last) = path.path.segments.last() else {
        return false;
    };
    let PathArguments::AngleBracketed(args) = &last.arguments else {
        return false;
    };
    last.ident == "EntityRef"
        && matches!(args.args.first(), Some(GenericArgument::Type(inner)) if quote!(#inner).to_string() == owner)
}

/// Resolve the generated field constant and let Rust check the variant's
/// nominal type before erasing it to its stored column.
pub(crate) fn frozen_when(attrs: &mut Attrs, fields: &[Field], child: bool) -> Result<TokenStream> {
    let Some(rule) = attrs.take("frozen_when")? else {
        return Ok(TokenStream::new());
    };
    if child {
        return Err(Error::new(
            rule.span(),
            "declare frozen_when on the class root",
        ));
    }
    let shape = "frozen_when(STATE = State::Released)";
    let [state] = rule.list(shape)? else {
        return Err(Error::new(rule.span(), format!("write `{shape}`")));
    };
    let Some(field) = fields
        .iter()
        .find(|f| state.path.is_ident(&constant(&f.ident)))
    else {
        return Err(Error::new(
            state.span(),
            "name the state field by its generated constant",
        ));
    };
    let ty = &field.ty;
    let name = &state.path;
    let variant = state.path()?;
    Ok(quote! {
        .__frozen_when({
            const { ::core::assert!(<#ty as ::worth_query_decl::lowering::FieldType>::IS_ENUM,
                "frozen_when requires an enum field"); }
            Self::#name.position()
        }, || <#ty as ::worth_query_decl::lowering::FieldType>::to_value(#variant))
    })
}
