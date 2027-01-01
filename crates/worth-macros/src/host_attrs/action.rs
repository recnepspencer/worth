//! `#[worth_query_host::action(...)]`: fn-attached installed action.

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Error, FnArg, ItemFn, Pat, Result, Type};

use super::{extract_generic_args, is_generic_param, strip_ref, struct_ident, unwrap_result};
use crate::rules::parse_attr_args;

pub(super) struct InputField {
    pub(super) ident: syn::Ident,
    pub(super) field_ty: Type,
    pub(super) pass_by_ref: bool,
    pub(super) worth_attrs: Vec<syn::Attribute>,
}

pub(crate) fn infer_draft_program(arg_ty: &Type) -> Result<Type> {
    extract_generic_args(strip_ref(arg_ty), "Draft")
        .or_else(|| extract_generic_args(strip_ref(arg_ty), "Tx"))
        .and_then(|args| args.first().copied().cloned())
        .ok_or_else(|| {
            Error::new(
                arg_ty.span(),
                "first parameter must be `d: &mut Draft<'_, Program, ThisAction>`",
            )
        })
}

fn is_occurrence_ty(ty: &Type) -> bool {
    let Type::Path(path) = strip_ref(ty) else {
        return false;
    };
    path.path
        .segments
        .last()
        .is_some_and(|seg| seg.ident == "Occurrence")
}

pub(super) fn extract_input_field(arg: &mut FnArg) -> Result<InputField> {
    let FnArg::Typed(pat_ty) = arg else {
        return Err(Error::new(
            arg.span(),
            "host-attached action functions must be free functions without `self`",
        ));
    };
    let Pat::Ident(pat_ident) = pat_ty.pat.as_ref() else {
        return Err(Error::new(
            pat_ty.pat.span(),
            "action parameters must be simple identifiers (e.g. `amount: i64`)",
        ));
    };
    let ident = pat_ident.ident.clone();
    let mut worth_attrs = Vec::new();
    pat_ty.attrs.retain(|attr| {
        if attr.path().is_ident("worth") {
            worth_attrs.push(attr.clone());
            false
        } else {
            true
        }
    });
    let (field_ty, pass_by_ref) = if let Type::Reference(r) = pat_ty.ty.as_ref() {
        ((*r.elem).clone(), true)
    } else {
        ((*pat_ty.ty).clone(), false)
    };
    Ok(InputField {
        ident,
        field_ty,
        pass_by_ref,
        worth_attrs,
    })
}

pub(crate) fn action(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let mut func: ItemFn = syn::parse(item)?;
    let fn_ident = func.sig.ident.clone();
    let vis = func.vis.clone();
    let mut attrs = parse_attr_args(attr, fn_ident.span())?;
    let ty_ident = struct_ident(&mut attrs, &fn_ident)?;
    if let Some(hook) = attrs.group("webhook")? {
        return super::webhook::emit(attrs, hook, ty_ident, func);
    }
    let with_types: Vec<Type> = match attrs.take("with")? {
        Some(entry) => entry.types()?.to_vec(),
        None => Vec::new(),
    };
    let projected = attrs.flag("part")?;
    let ephemeral = attrs.flag("ephemeral")?;
    let once = attrs.take("once_per")?;
    if ephemeral && once.is_some() {
        return Err(Error::new(
            fn_ident.span(),
            "ephemeral actions cannot declare once_per",
        ));
    }
    let once_per = once.is_some();
    let key = if let Some(field) = once {
        let field = field.path()?;
        quote! {
            fn once_per(&self) -> Result<Option<Vec<u8>>, ::worth_query_host::Error> {
                Ok(Some(::worth_query_decl::lowering::encode_column(&self.#field)?.into_vec()))
            }
        }
    } else {
        TokenStream::new()
    };
    let (installed, output) = if ephemeral {
        (quote!(EphemeralAction), quote!(Output))
    } else {
        (quote!(InstalledAction), quote!(Made))
    };
    let mut schedule = attrs.group("schedule")?;
    let scheduled_flag = schedule.is_some() || attrs.flag("schedule")?;

    let mut inputs_iter = func.sig.inputs.iter_mut();
    let Some(first_arg) = inputs_iter.next() else {
        return Err(Error::new(
            fn_ident.span(),
            "an action fn takes `d: &mut Draft<'_, Program, ThisAction>` as its first parameter",
        ));
    };
    let first_ty = match first_arg {
        FnArg::Typed(pt) => pt.ty.as_ref().clone(),
        FnArg::Receiver(r) => {
            return Err(Error::new(
                r.span(),
                "host-attached action functions must be free functions without `self`",
            ))
        }
    };
    let program_ty = infer_draft_program(&first_ty)?;
    let shared = extract_generic_args(strip_ref(&first_ty), "Tx").is_some();
    let projected_arg = if shared {
        quote!(&draft.part::<#program_ty>().transaction())
    } else {
        quote!(&mut draft.part::<#program_ty>())
    };
    let draft_arg = if shared {
        quote!(&__draft.transaction())
    } else {
        quote!(__draft)
    };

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
                "host-attached action functions must be free functions without `self`",
            ));
        }
    }

    let mut remaining: Vec<&mut FnArg> = inputs_iter.collect();
    let takes_occurrence = remaining.first().is_some_and(|arg| match arg {
        FnArg::Typed(pt) => is_occurrence_ty(pt.ty.as_ref()),
        FnArg::Receiver(_) => false,
    });
    if takes_occurrence {
        remaining.remove(0);
    }

    let mut fields = Vec::with_capacity(remaining.len());
    for arg in remaining {
        fields.push(extract_input_field(arg)?);
    }
    let mut defaults = TokenStream::new();
    if scheduled_flag || takes_occurrence {
        for field in &fields {
            let name = &field.ident;
            let Some(value) = schedule
                .as_mut()
                .map(|s| s.take(&name.to_string()))
                .transpose()?
                .flatten()
            else {
                return Err(Error::new(
                    name.span(),
                    format!("provide a scheduled value for `{name}` with `schedule({name} = ...)`"),
                ));
            };
            let expr = value.expr()?;
            defaults.extend(quote!(#name:#expr,));
        }
        if let Some(args) = schedule {
            args.finish("the scheduled action's input fields")?;
        }
    }

    let (ok_ty, err_ty) = if let syn::ReturnType::Type(_, ty) = &func.sig.output
        && let Type::Path(path) = ty.as_ref()
        && path
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident == "Done" && s.arguments.is_empty())
    {
        (
            syn::parse_quote!(()),
            syn::parse_quote!(::worth_query_host::Error),
        )
    } else if let syn::ReturnType::Type(_, ty) = &func.sig.output
        && let Some(args) = extract_generic_args(ty, "Done")
        && let [ok] = args.as_slice()
    {
        ((*ok).clone(), syn::parse_quote!(::worth_query_host::Error))
    } else {
        let (ok, err) = unwrap_result(&func.sig.output)?;
        (ok.clone(), err.clone())
    };

    let field_defs = fields.iter().map(|f| {
        let id = &f.ident;
        let ty = &f.field_ty;
        let w = &f.worth_attrs;
        quote!(#(#w)* pub #id: #ty)
    });
    let raw_attr = attrs.into_tokens();
    let synthetic: syn::DeriveInput = syn::parse_quote! {
        #[worth(#raw_attr)]
        #vis struct #ty_ident {
            #(#field_defs,)*
        }
    };
    let decl_impls = crate::action::derive_action(synthetic, TokenStream::new(), once_per)?;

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
    let where_predicates = &func.sig.generics.where_clause;
    let extra_resource_bounds: Vec<TokenStream> = if generic_program {
        with_types
            .iter()
            .map(|r| quote!(#program_ty: ::worth_query_decl::lowering::HasResource<#r>))
            .collect()
    } else {
        Vec::new()
    };
    let combined_where = combine_where(where_predicates, &extra_resource_bounds);

    let installed_impl = if takes_occurrence {
        TokenStream::new()
    } else if projected {
        if generic_program {
            return Err(Error::new(
                fn_ident.span(),
                "a part action takes its concrete part draft",
            ));
        }
        quote! {
            impl<P: ::worth_query_decl::lowering::Contains<#program_ty>> ::worth_query_host::#installed<P> for #ty_ident where #program_ty: ::worth_query_decl::lowering::ProjectResources<P> {
                type #output=#ok_ty; #key
                type Refusal=#err_ty;
                fn apply(draft:&mut ::worth_query_host::Draft<'_,P,Self>,__input:Self,resources:&P::Resources)->::core::result::Result<Self::#output,Self::Refusal>{
                    let __resources=&<#program_ty as ::worth_query_decl::lowering::ProjectResources<P>>::project_resources(resources);
                    #call_target(#projected_arg #(, #res_args)* #(, #field_args)*)
                }
            }
        }
    } else {
        quote! {
            impl #generics ::worth_query_host::#installed<#program_ty> for #ty_ident #combined_where {
                type #output = #ok_ty;
                #key
                type Refusal = #err_ty;

                fn apply(
                    __draft: &mut ::worth_query_host::Draft<'_, #program_ty, Self>,
                    __input: Self,
                    __resources: &<#program_ty as ::worth_query_decl::lowering::ProgramScope>::Resources,
                ) -> ::core::result::Result<Self::#output, Self::Refusal> {
                    let _ = (&__input, __resources);
                    #call_target(#draft_arg #(, #res_args)* #(, #field_args)*)
                }
            }
        }
    };

    let scheduled_impl = if scheduled_flag || takes_occurrence {
        let occurrence = takes_occurrence.then(|| quote!(, __occ));
        let (scope, params, bounds, setup, arg) = if projected {
            (
                quote!(P),
                quote!(<P: ::worth_query_decl::lowering::Contains<#program_ty>>),
                quote!(where #program_ty: ::worth_query_decl::lowering::ProjectResources<P>),
                quote!(let draft=__draft; let __resources= &<#program_ty as ::worth_query_decl::lowering::ProjectResources<P>>::project_resources(__resources);),
                projected_arg,
            )
        } else {
            (
                quote!(#program_ty),
                quote!(#generics),
                combined_where,
                TokenStream::new(),
                draft_arg,
            )
        };
        quote! {
            impl #params ::worth_query_host::ScheduledAction<#scope> for #ty_ident #bounds {
                fn apply_scheduled(
                    __draft: &mut ::worth_query_host::Draft<'_, #scope, Self>,
                    __occ: &::worth_query_host::Occurrence,
                    __resources: &<#scope as ::worth_query_decl::lowering::ProgramScope>::Resources,
                ) -> ::core::result::Result<(), ::worth_query_host::Error> {
                    #setup
                    let __input=Self{#defaults};
                    let _ = #call_target(#arg #(, #res_args)* #occurrence #(, #field_args)*)?;
                    ::core::result::Result::Ok(())
                }
            }
        }
    } else {
        TokenStream::new()
    };

    let struct_fields = fields.iter().map(|f| {
        let id = &f.ident;
        let ty = &f.field_ty;
        quote!(pub #id: #ty)
    });
    // Point missing write permissions at the authored action, including
    // when a part expands the method through a hidden macro path.
    let action = quote::quote_spanned! {fn_ident.span()=>
        #[derive(::core::clone::Clone)]
        #vis struct #ty_ident {
            #(#struct_fields,)*
        }
    };
    Ok(quote! {
        #func
        #action
        #decl_impls
        #installed_impl
        #scheduled_impl
    })
}

pub(super) fn combine_where(
    existing: &Option<syn::WhereClause>,
    extra: &[TokenStream],
) -> TokenStream {
    if extra.is_empty() {
        return quote!(#existing);
    }
    match existing {
        Some(wc) => {
            let preds = &wc.predicates;
            quote!(where #preds, #(#extra),*)
        }
        None => quote!(where #(#extra),*),
    }
}
