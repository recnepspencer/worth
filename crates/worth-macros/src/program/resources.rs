//! Typed compile-time resource slots for `worth_program!` and `worth_part!`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Ident, Index, Type};

use super::Kind;

pub(super) fn emit_resources(
    ident: &Ident,
    resources: &[Type],
    kind: Kind,
) -> (TokenStream, TokenStream) {
    if resources.is_empty() {
        let scope_items = quote! {
            type ResourceSlots = ();
            type Resources = ();
            fn finalize_resources(
                _slots: Self::ResourceSlots,
            ) -> ::core::result::Result<Self::Resources, &'static str> {
                ::core::result::Result::Ok(())
            }
        };
        let project = match kind {
            Kind::Part => quote! {
                impl<__WorthScope: ::worth_query_decl::lowering::Contains<#ident>>
                    ::worth_query_decl::lowering::ProjectResources<__WorthScope> for #ident
                {
                    fn project_resources(
                        _resources: &__WorthScope::Resources,
                    ) -> Self::Resources {}
                }
            },
            Kind::Whole => quote! {
                impl ::worth_query_decl::lowering::ProjectResources<#ident> for #ident {
                    fn project_resources(_resources: &Self::Resources) -> Self::Resources {}
                }
            },
        };
        return (scope_items, project);
    }

    let indices: Vec<Index> = (0..resources.len()).map(Index::from).collect();
    let scope_items = quote! {
        type ResourceSlots = (#(::core::option::Option<::std::sync::Arc<#resources>>,)*);
        type Resources = (#(::std::sync::Arc<#resources>,)*);
        fn required_resources() -> ::std::vec::Vec<(::core::any::TypeId, &'static str)> {
            ::std::vec![#((::core::any::TypeId::of::<#resources>(), ::core::any::type_name::<#resources>()),)*]
        }
        fn finalize_resources(
            slots: Self::ResourceSlots,
        ) -> ::core::result::Result<Self::Resources, &'static str> {
            ::core::result::Result::Ok((
                #(slots.#indices.ok_or_else(|| ::core::any::type_name::<#resources>())?,)*
            ))
        }
    };
    let has_impls = resources.iter().zip(&indices).map(|(r_ty, idx)| {
        quote! {
            impl ::worth_query_decl::lowering::HasResource<#r_ty> for #ident {
                fn get_resource(resources: &Self::Resources) -> &::std::sync::Arc<#r_ty> {
                    &resources.#idx
                }
                fn set_resource(slots: &mut Self::ResourceSlots, resource: ::std::sync::Arc<#r_ty>) {
                    slots.#idx = ::core::option::Option::Some(resource);
                }
            }
        }
    });
    let project = match kind {
        Kind::Part => quote! {
            impl<__WorthScope> ::worth_query_decl::lowering::ProjectResources<__WorthScope> for #ident
            where
                __WorthScope: ::worth_query_decl::lowering::Contains<#ident>
                    #(+ ::worth_query_decl::lowering::HasResource<#resources>)*,
            {
                fn project_resources(
                    resources: &__WorthScope::Resources,
                ) -> Self::Resources {
                    (#(::std::sync::Arc::clone(
                        <__WorthScope as ::worth_query_decl::lowering::HasResource<#resources>>::get_resource(resources)
                    ),)*)
                }
            }
        },
        Kind::Whole => quote! {
            impl ::worth_query_decl::lowering::ProjectResources<#ident> for #ident {
                fn project_resources(resources: &Self::Resources) -> Self::Resources {
                    resources.clone()
                }
            }
        },
    };
    (scope_items, quote!(#(#has_impls)* #project))
}
