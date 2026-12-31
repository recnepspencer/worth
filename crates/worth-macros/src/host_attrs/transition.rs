//! `#[worth_query_host::transition]`: fn-attached installed program transition.

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Error, FnArg, ItemFn, Result, Type};

use super::action::{combine_where, extract_input_field, infer_draft_program};
use super::{is_generic_param, struct_ident, unwrap_result};
use crate::rules::parse_attr_args;

pub(crate) fn transition(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let mut func: ItemFn = syn::parse(item)?;
    let fn_ident = func.sig.ident.clone();
    let vis = func.vis.clone();
    let mut attrs = parse_attr_args(attr, fn_ident.span())?;
    let ty_ident = struct_ident(&mut attrs, &fn_ident)?;
    let with_types: Vec<Type> = match attrs.take("with")? {
        Some(entry) => entry.types()?.to_vec(),
        None => Vec::new(),
    };
    attrs.finish("as, with")?;

    let mut inputs_iter = func.sig.inputs.iter_mut();
    let Some(first_arg) = inputs_iter.next() else {
        return Err(Error::new(
            fn_ident.span(),
            "a transition fn takes `d: &mut Draft<'_, Program, Transition>` as its first parameter",
        ));
    };
    let first_ty = match first_arg {
        FnArg::Typed(pt) => pt.ty.as_ref().clone(),
        FnArg::Receiver(r) => {
            return Err(Error::new(
                r.span(),
                "host-attached transition functions must be free functions without `self`",
            ))
        }
    };
    let program_ty = infer_draft_program(&first_ty)?;

    for res_ty in &with_types {
        let Some(res_arg) = inputs_iter.next() else {
            return Err(Error::new(
                res_ty.span(),
                "missing `&Resource` parameter matching `with = ...`",
            ));
        };
        if let FnArg::Receiver(r) = res_arg {
            return Err(Error::new(
                r.span(),
                "host-attached transition functions must be free functions without `self`",
            ));
        }
    }

    let mut fields = Vec::new();
    for arg in inputs_iter {
        fields.push(extract_input_field(arg)?);
    }

    let (ok_ty, err_ty) = unwrap_result(&func.sig.output)?;
    let ok_ty = ok_ty.clone();
    let err_ty = err_ty.clone();

    let res_args: Vec<TokenStream> = with_types
        .iter()
        .map(|res_ty| {
            quote!(::core::ops::Deref::deref(
                <#program_ty as ::worth_query_decl::lowering::HasResource<#res_ty>>::get_resource(__resources)
            ))
        })
        .collect();
    let field_args: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let id = &f.ident;
            if f.pass_by_ref {
                quote!(&__input.#id)
            } else {
                quote!(__input.#id)
            }
        })
        .collect();

    let generic_program = is_generic_param(&func, &program_ty);
    let call_target = if generic_program {
        let type_args = func.sig.generics.type_params().map(|tp| &tp.ident);
        quote!(#fn_ident::<#(#type_args),*>)
    } else {
        quote!(#fn_ident)
    };
    let generics = &func.sig.generics;
    let extra_resource_bounds: Vec<TokenStream> = if generic_program {
        with_types
            .iter()
            .map(|r| quote!(#program_ty: ::worth_query_decl::lowering::HasResource<#r>))
            .collect()
    } else {
        Vec::new()
    };
    let combined_where = combine_where(&func.sig.generics.where_clause, &extra_resource_bounds);

    let struct_fields = fields.iter().map(|f| {
        let id = &f.ident;
        let ty = &f.field_ty;
        quote!(pub #id: #ty)
    });
    Ok(quote! {
        #func
        #vis struct #ty_ident {
            #(#struct_fields,)*
        }
        impl #generics ::worth_query_host::InstalledTransition<#program_ty> for #ty_ident #combined_where {
            type Output = #ok_ty;
            type Refusal = #err_ty;

            fn apply(
                __draft: &mut ::worth_query_host::Draft<'_, #program_ty, ::worth_query_decl::lowering::Transition>,
                __input: Self,
                __resources: &<#program_ty as ::worth_query_decl::lowering::ProgramScope>::Resources,
            ) -> ::core::result::Result<Self::Output, Self::Refusal> {
                let _ = (&__input, __resources);
                #call_target(__draft #(, #res_args)* #(, #field_args)*)
            }
        }
    })
}
