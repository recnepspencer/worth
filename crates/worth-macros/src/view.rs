//! The typed view of an entity row: one field per declared field, open
//! fields as their values, gated fields as `Disclosed<T>` and secrets as
//! `Sealed<T>`. It is named `<Entity>View` unless `view = "Name"` names
//! it, so it need not collide with an application's own type.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Error, Ident, Result, Visibility};

use crate::attr::Attrs;
use crate::fields::Field;

/// The name of `ident`'s view: `view = "Name"`, or `<ident>View`.
pub(crate) fn view_name(ident: &Ident, attrs: &mut Attrs) -> Result<Ident> {
    let Some(entry) = attrs.take("view")? else {
        return Ok(format_ident!("{}View", ident));
    };
    let name = entry.str()?;
    let refuse = |why: &str| Error::new(entry.span(), format!("`view = \"{name}\"` {why}"));
    // Exactly one plain identifier: no surrounding space, comment or raw
    // `r#` prefix, any of which the parser would accept around one.
    let invalid = || refuse("is not a Rust type name: give one such as \"TaskRow\"");
    let view: Ident = syn::parse_str(&name).map_err(|_| invalid())?;
    if view != name || name.starts_with("r#") {
        return Err(invalid());
    }
    match view == *ident {
        true => Err(refuse("names the entity itself; its view is another type")),
        false => Ok(Ident::new(&name, entry.span())),
    }
}

/// The view struct named `view`, and the `type View`, `fn view` and
/// `type Openness` items of the entity's `WorthEntity` impl.
pub(crate) fn emit_view(
    (ident, view): (&Ident, &Ident),
    vis: &Visibility,
    fields: &[Field],
) -> (TokenStream, TokenStream) {
    let mut members = Vec::new();
    let mut reads = Vec::new();
    let mut checks = Vec::new();
    let mut open = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let (name, ty, field_vis) = (&field.ident, &field.ty, &field.vis);
        let secret = quote!({ <#ty as ::worth_query_decl::FieldType>::SHAPE.is_secret() });
        open.push(match field.gated {
            true => quote!(false),
            false => quote!(!#secret),
        });
        let (shown, read) = if field.gated {
            checks.push(quote_spanned! {ty.span()=>
                const _: () = ::core::assert!(
                    !<#ty as ::worth_query_decl::FieldType>::SHAPE.is_secret(),
                    "a secret field is sealed already; remove `sensitive` or `capability`",
                );
            });
            (
                quote!(::worth_query_decl::Disclosed<#ty>),
                quote!(slots.disclosed::<#ty>(#index)?),
            )
        } else {
            (
                quote_spanned!(ty.span()=> <#ty as ::worth_query_decl::Shown<#secret>>::View),
                quote!(slots.shown::<#ty, #secret>(#index)?),
            )
        };
        members.push(quote!(#field_vis #name: #shown));
        reads.push(quote!(#name: #read));
    }
    let doc = format!("A `{ident}` row as one reader observes it.");
    let item = quote! {
        #[doc = #doc]
        #[allow(dead_code)]
        #vis struct #view { #(#members),* }
        #(#checks)*
    };
    let items = quote! {
        type View = #view;
        #[allow(unused_variables)]
        fn view(
            slots: &[::core::option::Option<::worth_query_decl::DisclosedField>],
        ) -> ::core::result::Result<#view, ::worth_query_decl::Error> {
            let slots = ::worth_query_decl::ViewSlots::admit::<Self>(slots)?;
            ::core::result::Result::Ok(#view { #(#reads),* })
        }
        type Openness = ::worth_query_decl::Openness<{ true #(&& #open)* }>;
    };
    (item, items)
}
