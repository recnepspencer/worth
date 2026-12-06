//! Row-scoped nominal keys keep wire names independent of Rust type names.
use super::grammar::{Column, RecordDeclaration};
use crate::grammar::field_selector::{column_key, column_member};
use crate::{facade_paths::fragment, grammar::Header};
use proc_macro2::TokenStream;
use quote::{format_ident, quote, ToTokens};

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

pub(super) fn write_bundle(header: &Header<'_>, record: &RecordDeclaration) -> TokenStream {
    let Some((fragment_type, entity)) = &record.selections else {
        return TokenStream::new();
    };
    let (row, vis) = (header.ident, header.visibility);
    let (parameters, arguments, constraints) = header.split();
    let frag = fragment();
    let group = format_ident!("__Worth{}WritableColumns", row);
    let initializable = record
        .columns
        .iter()
        .filter(|column| !column.optional_record);
    let writable = initializable
        .clone()
        .filter(|column| writable_scalar(column));
    let mut used_types = std::collections::BTreeSet::new();
    crate::hygiene::collect_stream_idents(header.generics.to_token_stream(), &mut used_types);
    crate::hygiene::collect_stream_idents(quote!(#row #fragment_type #entity), &mut used_types);
    let visitor = crate::hygiene::fresh_ident(
        "__WorthColumnVisitor",
        proc_macro2::Span::mixed_site(),
        &mut used_types,
    );
    let visit = syn::Ident::new("__worth_columns", proc_macro2::Span::mixed_site());
    let init_members = initializable.map(|column| &column.member);
    let write_members = writable.clone().map(|column| &column.member);
    let selectors = writable.clone().map(|column| {
        let member = &column.member;
        let key = column_key(row, member);
        quote! {
            impl #parameters #frag::WritableRecordColumn for #key #arguments #constraints {}
        }
    });
    let fields = writable.clone().map(|column| {
        let member = &column.member;
        let key = column_key(row, member);
        quote!(pub #member: #frag::Column<#key #arguments, #row #arguments>)
    });
    let members = writable.map(|column| &column.member);
    let mut used_names = record
        .columns
        .iter()
        .map(|column| crate::grammar::member_name(&column.member))
        .collect();
    let marker = crate::hygiene::fresh_ident(
        "__worth_record",
        proc_macro2::Span::mixed_site(),
        &mut used_names,
    );
    quote! {
        #(#selectors)*
        #[doc(hidden)]
        #[allow(dead_code, non_snake_case)]
        #vis struct #group #parameters #constraints {
            #(#fields,)*
            #marker: ::core::marker::PhantomData<fn() -> #row #arguments>,
        }

        impl #parameters #row #arguments #constraints {
            /// Scalar columns granted by `access(write_records: [Self];)`.
            #[allow(dead_code)]
            #vis const WRITABLE_COLS: #group #arguments = #group {
                #(#members: Self::COL.#members.for_record_write(),)*
                #marker: ::core::marker::PhantomData,
            };
        }

        impl #parameters #frag::RecordWriteBundle for #row #arguments #constraints {
            type Fragment = #fragment_type;
            type Entity = #entity;

            fn initializable_columns<#visitor: #frag::RecordWriteColumns<#fragment_type, #entity>>(
                #visit: #visitor,
            ) -> #visitor {
                #visit #(.column(Self::COL.#init_members))*
            }

            fn writable_columns<#visitor: #frag::RecordWriteColumns<#fragment_type, #entity>>(
                #visit: #visitor,
            ) -> #visitor {
                #visit #(.writable_column(Self::WRITABLE_COLS.#write_members))*
            }
        }
    }
}

fn writable_scalar(column: &Column) -> bool {
    !(column.read_only || column.equality && column.unique)
}
