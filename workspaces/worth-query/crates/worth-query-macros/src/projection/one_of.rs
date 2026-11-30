//! A one-of slot projects a whole exclusive enum through its declared group.
use super::grammar::{OneOfSlot, Slot};
use super::hygiene::ProjectionHygiene;
use crate::facade_paths::{declaration, host};
use crate::grammar::{option_inner, Once};
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{DeriveInput, Ident, Type};

/// `Option<Enum>` reads a group its entity may leave without a case.
pub(super) fn parse(group: Once<Type>, ty: &Type) -> Option<OneOfSlot> {
    Some(OneOfSlot {
        group: group.optional()?,
        optional: option_inner(ty).is_some(),
    })
}

/// `fn selector<Q>()`: the query-bound selector of one one-of slot.
pub(super) fn selector(
    input: &DeriveInput,
    module: &Ident,
    slot: &Slot,
    one_of: &OneOfSlot,
    names: &ProjectionHygiene,
) -> TokenStream {
    let (decl, vis, group) = (declaration(), &input.vis, &one_of.group);
    let (schema_alias, q_ty) = (&names.schema_type, &names.q_ty);
    let (selector, output, marker) = (&slot.selector, &slot.output, &slot.marker);
    let query = quote!(#decl::application_query);
    let (presence, constructor) = if one_of.optional {
        (quote!(OptionalOneOf), quote!(optional))
    } else {
        (quote!(RequiredOneOf), quote!(required))
    };
    let doc = format!("The `{}` one-of slot of a query.", output.value());
    quote_spanned! {group.span()=>
        #[doc = #doc]
        #vis fn #selector<#q_ty>() -> #query::ApplicationQueryOneOfRef<
            #q_ty, #module::#marker, #schema_alias, #group, #query::#presence,
        > {
            #query::ApplicationQueryOneOfRef::#constructor(#output)
        }
    }
}

/// The row method that reads this slot.
pub(super) fn read(one_of: &OneOfSlot) -> TokenStream {
    if one_of.optional {
        quote!(optional_one_of)
    } else {
        quote!(one_of)
    }
}

/// Heap bytes of the projected enum, measured through its own case row.
pub(super) fn heap_bytes(member: &Ident, one_of: &OneOfSlot) -> TokenStream {
    let (graph, group) = (host(), &one_of.group);
    let measure = quote_spanned!(group.span()=> #graph::primary_graph::one_of_heap_bytes::<#group>);
    if one_of.optional {
        quote!(self.#member.as_ref().map_or(0usize, #measure))
    } else {
        quote!(#measure(&self.#member))
    }
}
