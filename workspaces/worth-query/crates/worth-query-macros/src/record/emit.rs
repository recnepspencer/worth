//! The aspect marker, its `Record` shape and its column selectors,
//! written as the `field(..).and(..).build(..)` chain a hand-written record uses.
use super::grammar::RecordDeclaration;
use crate::{facade_paths::fragment, grammar::Header};
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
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
    let legacy = selections(input, record);
    let columns = super::selectors::columns(&header, record);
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
        #legacy
        #columns
    }
}

/// The opted-in aliases: one per column, plus zero-string typed selectors on both the row
/// (`Row::select_<field>()`, `Row::<FIELD>`) and its aspect marker
/// (`Aspect::<field>()`, and `Aspect::<FIELD>` when distinct from field names).
/// An application uses only some of them, so unused items never warn.
fn selections(input: &DeriveInput, record: &RecordDeclaration) -> TokenStream {
    if !record.legacy_aliases {
        return TokenStream::new();
    }
    let Some((fragment_type, entity)) = &record.selections else {
        return TokenStream::new();
    };
    let (frag, row, vis, aspect) = (fragment(), &input.ident, &input.vis, &record.aspect);
    let columns: Vec<_> = record
        .columns
        .iter()
        .filter_map(|column| {
            let sel = column.selection.as_ref()?;
            Some((column, sel))
        })
        .collect();
    let aliases = columns
        .iter()
        .filter(|(_, sel)| &sel.alias != row && &sel.alias != aspect)
        .map(|(column, sel)| {
            let (alias, stored) = (&sel.alias, &column.stored);
            quote_spanned! {stored.span()=>
                #[allow(dead_code)]
                #vis type #alias = #frag::FieldSelection<#fragment_type, #entity, #aspect, #stored>;
            }
        });
    let row_selectors = columns.iter().map(|(column, sel)| {
        let (name, select_fn, const_name, stored) = (
            &column.column,
            &sel.select_fn,
            &sel.const_name,
            &column.stored,
        );
        let alias = &sel.alias;
        let alias = if alias == row || alias == aspect {
            quote!(#frag::FieldSelection<#fragment_type, #entity, #aspect, #stored>)
        } else {
            quote!(#alias)
        };
        let const_item = (const_name != "COL").then(|| {
            quote! {
                #[allow(dead_code, non_upper_case_globals)]
                #vis const #const_name: #alias = <#alias>::at(#name);
            }
        });
        quote! {
            #const_item
            #[allow(dead_code, non_snake_case)]
            #vis const fn #select_fn() -> #alias {
                <#alias>::at(#name)
            }
        }
    });
    let aspect_selectors = columns.iter().map(|(column, sel)| {
        let (name, member, const_name, stored) = (
            &column.column,
            &column.member,
            &sel.const_name,
            &column.stored,
        );
        let alias = &sel.alias;
        let alias = if alias == row || alias == aspect {
            quote!(#frag::FieldSelection<#fragment_type, #entity, #aspect, #stored>)
        } else {
            quote!(#alias)
        };
        let const_item = sel.emit_aspect_const.then(|| {
            quote! {
                #[allow(dead_code, non_upper_case_globals)]
                #vis const #const_name: #alias = <#alias>::at(#name);
            }
        });
        quote! {
            #const_item
            #[allow(dead_code, non_snake_case)]
            #vis const fn #member() -> #alias {
                <#alias>::at(#name)
            }
        }
    });
    quote! {
        #(#aliases)*
        impl #row {
            #(#row_selectors)*
        }
        impl #aspect {
            #(#aspect_selectors)*
        }
    }
}
