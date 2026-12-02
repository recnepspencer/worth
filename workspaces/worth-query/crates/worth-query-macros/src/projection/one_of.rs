//! A one-of slot projects a whole exclusive enum through its declared group.
use super::grammar::{OneOfSlot, Slot};
use super::hygiene::ProjectionHygiene;
use crate::facade_paths::{declaration, host};
use crate::grammar::{option_inner, Once};
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use std::collections::BTreeSet;
use syn::spanned::Spanned;
use syn::{DeriveInput, Ident, Type};

/// `Option<Enum>` reads a group its entity may leave without a case, or a
/// case subset whose unselected cases project as `None`.
pub(super) fn parse(
    group: Once<Type>,
    cases: Once<Vec<Type>>,
    ty: &Type,
) -> syn::Result<Option<OneOfSlot>> {
    let Some(group) = group.optional() else {
        return Ok(None);
    };
    let optional = option_inner(ty).is_some();
    let cases_span = cases.span();
    let cases = cases.optional();
    if let Some(selected) = &cases {
        let span = cases_span.unwrap_or_else(|| group.span());
        if selected.is_empty() {
            return Err(syn::Error::new(
                span,
                "one-of `cases(..)` requires at least one case aspect",
            ));
        }
        if !optional {
            return Err(syn::Error::new(
                span,
                "one-of `cases(..)` requires an `Option<..>` field because unselected cases project as `None`",
            ));
        }
        let mut seen = BTreeSet::new();
        for case in selected {
            if !seen.insert(quote!(#case).to_string()) {
                return Err(syn::Error::new_spanned(
                    case,
                    "duplicate case aspect in `cases(..)`",
                ));
            }
        }
    }
    Ok(Some(OneOfSlot {
        group,
        optional,
        cases,
    }))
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
    let (presence, body) = match (&one_of.cases, one_of.optional) {
        (Some(cases), _) => (
            quote!(OptionalOneOf),
            quote! {
                const __WORTH_ONE_OF_CASE_NAMES: &[#query::OneOfCaseName<#group>] = &[
                    #(#query::one_of_case_name::<#group, #cases, _>(),)*
                ];
                const __WORTH_ONE_OF_CASES: #query::OneOfCaseSelection<#group> =
                    #query::OneOfCaseSelection::<#group>::from_verified_cases(
                        __WORTH_ONE_OF_CASE_NAMES,
                    );
                #query::ApplicationQueryOneOfRef::optional_cases(#output, __WORTH_ONE_OF_CASES)
            },
        ),
        (None, true) => (
            quote!(OptionalOneOf),
            quote!(#query::ApplicationQueryOneOfRef::optional(#output)),
        ),
        (None, false) => (
            quote!(RequiredOneOf),
            quote!(#query::ApplicationQueryOneOfRef::required(#output)),
        ),
    };
    let doc = format!("The `{}` one-of slot of a query.", output.value());
    quote_spanned! {group.span()=>
        #[doc = #doc]
        #vis fn #selector<#q_ty>() -> #query::ApplicationQueryOneOfRef<
            #q_ty, #module::#marker, #schema_alias, #group, #query::#presence,
        > {
            #body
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
