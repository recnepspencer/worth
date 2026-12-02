//! Row-scoped nominal keys keep wire names independent of Rust type names.
use super::grammar::RecordDeclaration;
use crate::grammar::field_selector::{column_key, column_member};
use crate::{facade_paths::fragment, grammar::Header};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

pub(super) fn columns(header: &Header<'_>, record: &RecordDeclaration) -> TokenStream {
    let Some((fragment_type, entity)) = &record.selections else {
        return TokenStream::new();
    };
    let (row, vis, aspect) = (header.ident, header.visibility, &record.aspect);
    let (parameters, arguments, constraints) = header.split();
    let frag = fragment();
    let group = format_ident!("__Worth{}Columns", row);
    let mut used_names = record
        .columns
        .iter()
        .map(|column| crate::grammar::member_name(&column.member))
        .collect();
    let marker_field = crate::hygiene::fresh_ident(
        "__worth_record",
        proc_macro2::Span::mixed_site(),
        &mut used_names,
    );
    let columns = record.columns.iter().map(|column| {
        let key = column_key(row, &column.member);
        let (value, path) = (&column.stored, &column.column);
        let member = column_member(&column.member);
        let selector = selector_kind(column.optional_record);
        let marker = quote!(::core::marker::PhantomData<fn() -> #row #arguments>);
        quote! {
            #[allow(non_camel_case_types)]
            #[doc(hidden)]
            #vis struct #key #parameters (#marker) #constraints;
            impl #parameters #frag::ColumnKey for #key #arguments #constraints {
                type Fragment = #fragment_type;
                type Entity = #entity;
                type Aspect = #aspect #arguments;
                type Value = #value;
                const PATH: &'static str = #path;
            }
            impl #parameters #frag::RecordColumnMember<#member> for #row #arguments #constraints {
                type Selector = #frag::#selector<#key #arguments>;
                type WriteMarker = #key #arguments;
            }
        }
    });
    let fields = record.columns.iter().map(|column| {
        let member = &column.member;
        let key = column_key(row, member);
        let selector = selector_kind(column.optional_record);
        quote!(pub #member: #frag::#selector<#key #arguments>)
    });
    let members = record.columns.iter().map(|column| {
        let member = &column.member;
        let selector = selector_kind(column.optional_record);
        quote!(#member: #frag::#selector::new())
    });
    // The final private field keeps the generic header even on an empty record.
    quote! {
        #(#columns)*
        #[doc(hidden)]
        #[allow(dead_code, non_snake_case)]
        #vis struct #group #parameters #constraints {
            #(#fields,)*
            #marker_field: ::core::marker::PhantomData<fn() -> #row #arguments>,
        }

        impl #parameters #row #arguments #constraints {
            #[allow(dead_code)]
            #vis const COL: #group #arguments = #group {
                #(#members,)*
                #marker_field: ::core::marker::PhantomData,
            };
        }
    }
}

fn selector_kind(optional: bool) -> TokenStream {
    if optional {
        quote!(OptionalRecordColumn)
    } else {
        quote!(Column)
    }
}
