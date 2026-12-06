//! The aspect marker, its `Record` shape and its column selectors,
//! written as the `field(..).and(..).build(..)` chain a hand-written record uses.
use super::grammar::RecordDeclaration;
use crate::{facade_paths::fragment, grammar::Header};
use proc_macro2::TokenStream;
use quote::quote;
use syn::DeriveInput;

pub(super) fn record(input: &DeriveInput, record: &RecordDeclaration) -> TokenStream {
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (frag, row, vis) = (fragment(), header.ident, header.visibility);
    let row_type = quote!(#row #arguments);
    let RecordDeclaration {
        bindings,
        aspect,
        aspect_name,
        ..
    } = record;
    let row_binder = syn::Ident::new("__worth_record_row", proc_macro2::Span::mixed_site());
    let skipped = &record.skipped;
    let members: Vec<_> = record.columns.iter().map(|column| &column.member).collect();
    let binders: Vec<_> = (0..members.len())
        .map(|index| {
            syn::Ident::new(
                &format!("__worth_record_field_{index}"),
                proc_macro2::Span::mixed_site(),
            )
        })
        .collect();
    let shape = super::shape::shape(&row_type, &row_binder, &record.columns);
    let fields = super::shape::constructor_fields(&binders);
    let declared = record.selections.as_ref().map(|(fragment, entity)| {
        quote! {
            impl #parameters #frag::DeclaredAspect for #aspect #arguments #constraints {
                type Fragment = #fragment;
                type Entity = #entity;
            }
        }
    });
    let columns = super::selectors::columns(&header, record);
    let write_bundle = super::selectors::write_bundle(&header, record);
    let aspect_marker = if header.generics.params.is_empty() {
        quote!(#vis struct #aspect;)
    } else {
        quote!(
            #vis struct #aspect #parameters (::core::marker::PhantomData<fn() -> #row_type>)
                #constraints;
        )
    };
    quote! {
        #aspect_marker
        impl #parameters #frag::Aspect for #aspect #arguments #constraints {
            const NAME: &'static str = #aspect_name;
            type Row = #row_type;
        }
        // Column reads are spanned to their fields so a non-`Clone` column is
        // refused there; a `Copy` column must not report `clone_on_copy`.
        #[allow(clippy::clone_on_copy, non_snake_case)]
        impl #parameters #frag::Record<#row_type> for #bindings #constraints {
            fn record() -> impl #frag::Shape<#row_type, Self> {
                #[allow(dead_code)]
                fn #row_binder() {}
                #(
                    #[allow(dead_code)]
                    fn #binders() {}
                )*
                 #shape.build(|#fields _: &mut <Self as #frag::BindingSet>::Work<'_>| {
                    ::core::result::Result::Ok::<_, ::core::convert::Infallible>(
                        #row { #(#members: #binders,)* #(#skipped: ::core::marker::PhantomData,)* },
                    )
                })
            }
        }
        #declared
        #columns
        #write_bundle
    }
}
