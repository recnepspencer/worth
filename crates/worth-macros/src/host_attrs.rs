//! Fn-attached pure host attributes:
//! - `#[worth_query_host::action(...)]`
//! - `#[worth_query_host::transition]`
//! - `#[worth_query_host::settle(...)]`
//! - `#[worth_query_host::question(...)]`
//! - `#[worth_query_host::approval_case(...)]`
//! - `#[worth_query_host::admit(for = AnswerEntity)]`

mod action;
mod admit;
mod supplier;
mod transition;
mod webhook;
pub(crate) use action::{action, infer_draft_program};
pub(crate) use admit::admit;
pub(crate) use transition::transition;

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Error, FnArg, GenericArgument, ItemFn, PathArguments, Result, ReturnType, Type};

use crate::attr::Attrs;
use crate::fields::snake_to_pascal;
use crate::rules::parse_attr_args;

fn struct_ident(attrs: &mut Attrs, fn_ident: &syn::Ident) -> Result<syn::Ident> {
    match attrs.take("as")? {
        Some(entry) => entry
            .path()?
            .get_ident()
            .cloned()
            .ok_or_else(|| Error::new(entry.span(), "write `as = TypeName`")),
        None => Ok(snake_to_pascal(fn_ident)),
    }
}

fn fn_arg_type(arg: &FnArg) -> Result<&Type> {
    match arg {
        FnArg::Typed(pat) => Ok(&pat.ty),
        FnArg::Receiver(r) => Err(Error::new(
            r.span(),
            "host-attached declaration functions must be free functions without `self`",
        )),
    }
}

fn strip_ref(ty: &Type) -> &Type {
    if let Type::Reference(r) = ty {
        &r.elem
    } else {
        ty
    }
}

pub(crate) fn extract_generic_args<'a>(
    ty: &'a Type,
    expected_ident: &str,
) -> Option<Vec<&'a Type>> {
    let Type::Path(path) = ty else {
        return None;
    };
    let last = path.path.segments.last()?;
    if last.ident != expected_ident {
        return None;
    }
    let PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    Some(
        args.args
            .iter()
            .filter_map(|arg| {
                if let GenericArgument::Type(t) = arg {
                    Some(t)
                } else {
                    None
                }
            })
            .collect(),
    )
}

fn unwrap_result(ret: &ReturnType) -> Result<(&Type, &Type)> {
    let ReturnType::Type(_, ty) = ret else {
        return Err(Error::new(
            ret.span(),
            "declaration function must return `Result<Output, ...>`",
        ));
    };
    let Some(args) = extract_generic_args(ty, "Result") else {
        return Err(Error::new(
            ty.span(),
            "declaration function must return `Result<Output, Error>`",
        ));
    };
    match args.as_slice() {
        [ok, err] => Ok((*ok, *err)),
        _ => Err(Error::new(
            ty.span(),
            "expected `Result<Output, Error>` with two type arguments",
        )),
    }
}

fn infer_subject(ty: &Type) -> Result<Type> {
    for wrapper in ["EntityRef", "GroupRef", "ComponentRef"] {
        if let Some(args) = extract_generic_args(ty, wrapper)
            && let [inner] = args.as_slice()
        {
            return Ok((*inner).clone());
        }
    }
    Err(Error::new(
        ty.span(),
        "expected `EntityRef<E>`, `GroupRef<G>`, or `ComponentRef<C>` as the second parameter",
    ))
}

fn infer_confined_program(arg_ty: &Type) -> Result<Type> {
    extract_generic_args(strip_ref(arg_ty), "Reads")
        .and_then(|args| args.first().copied().cloned())
        .ok_or_else(|| {
            Error::new(
                arg_ty.span(),
                "first parameter must be `&Reads<'_, Program, ThisType>`",
            )
        })
}

fn is_generic_param(func: &ItemFn, ty: &Type) -> bool {
    func.sig
        .generics
        .type_params()
        .any(|tp| matches!(ty, Type::Path(p) if p.path.is_ident(&tp.ident)))
}

/// `#[worth_query_host::settle(name = "...", reads(...), ...)]`
pub(crate) fn producer(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    if let Ok(decl) = syn::parse::<syn::ItemStruct>(item.clone()) {
        let args = TokenStream::from(attr);
        return Ok(quote! {
            #[derive(::worth_query_decl::WorthReduction)]
            #[worth(#args)]
            #decl
        });
    }
    let func: ItemFn = syn::parse(item)?;
    let fn_ident = &func.sig.ident;
    let vis = &func.vis;
    let mut attrs = parse_attr_args(attr, fn_ident.span())?;
    let ty_ident = struct_ident(&mut attrs, fn_ident)?;
    if let Some(mut pair) = attrs.group("pairs")? {
        let detail = attrs
            .take("with_detail")?
            .map(|d| d.path().cloned())
            .transpose()?;
        let handler = detail.map_or_else(|| quote!(()), |f| quote!(::std::boxed::Box::new(#f)));
        for entry in attrs.into_entries() {
            pair.restore(entry);
        }
        let args = pair.into_tokens();
        let decl = crate::pairs::derive(syn::parse_quote! {
            #[worth(#args)]
            #vis struct #ty_ident;
        })?;
        return Ok(quote! {
            #func
            #vis struct #ty_ident;
            #decl
            impl ::worth_query_decl::__macro::WorthDeclaration for #ty_ident {
                type Kind = ::worth_query_decl::lowering::PairProducer;
                type Binding = ::worth_query_decl::__macro::HostBound;
                const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                    ::worth_query_decl::__macro::ProgramEntry::PairProducer(
                        <Self as ::worth_query_decl::lowering::WorthPairProducer>::PAIRS
                    );
            }
            impl<P> ::worth_query_open::AutoInstall<P> for #ty_ident
            where P: ::worth_query_decl::WorthProgram
                + ::worth_query_decl::lowering::Declares<::worth_query_decl::lowering::PairProducer, Self>
                + ::worth_query_decl::lowering::Declares<::worth_query_decl::lowering::Settled,
                    <Self as ::worth_query_decl::lowering::WorthPairProducer>::Row>
            {
                fn install(builder: ::worth_query_open::HomeBuilder<P>) -> ::worth_query_open::HomeBuilder<P> {
                    builder.bind_pair_producer::<Self>(#fn_ident, #handler)
                }
            }
        });
    }
    let args: Vec<&Type> = func
        .sig
        .inputs
        .iter()
        .map(fn_arg_type)
        .collect::<Result<_>>()?;
    let (subject_ty, is_row_writer) = match args.as_slice() {
        [_, subj] => (infer_subject(subj)?, false),
        [_, subj, _rows] => (infer_subject(subj)?, true),
        _ => {
            return Err(Error::new(
                fn_ident.span(),
                "a producer fn takes `(r: &mut ProducerReads<'_, T>, subject)` or `(r: &mut ProducerReads<'_, T>, subject, rows: &mut RowSet<T>)`",
            ))
        }
    };
    let (ok_ty, err_ty) = unwrap_result(&func.sig.output)?;

    let mut extra = Vec::new();
    if !attrs.has("subject") {
        extra.push(quote!(subject = #subject_ty));
    }
    if let Some(verdict_args) = extract_generic_args(ok_ty, "Verdict")
        && let [pass, fail] = verdict_args.as_slice()
        && !attrs.has("check")
    {
        extra.push(quote!(check(pass = #pass, fail = #fail)));
    } else {
        if !attrs.has("output") {
            extra.push(quote!(output = #ok_ty));
        }
        if !attrs.has("refusal")
            && let Some(ref_args) = extract_generic_args(err_ty, "Unproduced")
            && let [refusal] = ref_args.as_slice()
        {
            extra.push(quote!(refusal = #refusal));
        }
    }

    let raw_attr = attrs.into_tokens();
    let synthetic: syn::DeriveInput = syn::parse_quote! {
        #[worth(#raw_attr #(, #extra)*)]
        #vis struct #ty_ident;
    };
    let decl_impls = crate::producer::derive(synthetic, crate::producer::Mode::Settled)?;
    let install_method = if is_row_writer {
        quote!(bind_row_producer)
    } else {
        quote!(bind_producer)
    };
    Ok(quote! {
        #func
        #vis struct #ty_ident;
        #decl_impls
        impl ::worth_query_decl::__macro::WorthDeclaration for #ty_ident {
            type Kind = ::worth_query_decl::lowering::Producer;
            type Binding = ::worth_query_decl::__macro::HostBound;
            const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                ::worth_query_decl::__macro::ProgramEntry::Producer(
                    <Self as ::worth_query_decl::lowering::WorthProducer>::PRODUCER
                );
        }
        impl<P> ::worth_query_open::AutoInstall<P> for #ty_ident
        where
            P: ::worth_query_decl::WorthProgram
                + ::worth_query_decl::lowering::Declares<::worth_query_decl::lowering::Producer, Self>
                + ::worth_query_decl::lowering::Declares<
                    ::worth_query_decl::lowering::Entity,
                    <<Self as ::worth_query_decl::lowering::SettledProducer>::Subject as ::worth_query_decl::lowering::WorthSubject>::Input,
                >,
        {
            fn install(builder: ::worth_query_open::HomeBuilder<P>) -> ::worth_query_open::HomeBuilder<P> {
                builder.#install_method::<Self>(#fn_ident)
            }
        }
    })
}

/// `#[worth_query_host::question(name = "...", ...)]`
pub(crate) fn recipe(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let func: ItemFn = syn::parse(item)?;
    let fn_ident = &func.sig.ident;
    let vis = &func.vis;
    let mut attrs = parse_attr_args(attr, fn_ident.span())?;
    let ty_ident = struct_ident(&mut attrs, fn_ident)?;
    let args: Vec<&Type> = func
        .sig
        .inputs
        .iter()
        .map(fn_arg_type)
        .collect::<Result<_>>()?;
    let [confined_ty, question_arg] = args.as_slice() else {
        return Err(Error::new(
            fn_ident.span(),
            "a recipe fn takes `(r: &Reads<'_, Program, ThisRecipe>, question: &Q)`",
        ));
    };
    let question_ty = strip_ref(question_arg).clone();
    let supply = supplier::emit(
        &mut attrs,
        vis,
        &ty_ident,
        &infer_confined_program(confined_ty)?,
    )?;
    let (ok_ty, err_ty) = unwrap_result(&func.sig.output)?;

    let mut extra = Vec::new();
    if !attrs.has("question") {
        extra.push(quote!(question = #question_ty));
    }
    if !attrs.has("output") {
        extra.push(quote!(output = #ok_ty));
    }
    if !attrs.has("refusal")
        && let Some(ref_args) = extract_generic_args(err_ty, "Demanded")
        && let [refusal] = ref_args.as_slice()
    {
        extra.push(quote!(refusal = #refusal));
    }

    let raw_attr = attrs.into_tokens();
    let synthetic: syn::DeriveInput = syn::parse_quote! {
        #[worth(#raw_attr #(, #extra)*)]
        #vis struct #ty_ident;
    };
    let decl_impls = crate::producer::derive(synthetic, crate::producer::Mode::Recipe)?;
    let program_ty = infer_confined_program(confined_ty)?;
    let auto_install = if is_generic_param(&func, &program_ty) {
        let generics = &func.sig.generics;
        let where_clause = &func.sig.generics.where_clause;
        quote! {
            impl #generics ::worth_query_open::AutoInstall<#program_ty> for #ty_ident #where_clause {
                fn install(builder: ::worth_query_open::HomeBuilder<#program_ty>) -> ::worth_query_open::HomeBuilder<#program_ty> {
                    builder.bind_recipe::<Self>(#fn_ident::<#program_ty>)
                }
            }
        }
    } else {
        quote! {
            impl ::worth_query_open::AutoInstall<#program_ty> for #ty_ident {
                fn install(builder: ::worth_query_open::HomeBuilder<#program_ty>) -> ::worth_query_open::HomeBuilder<#program_ty> {
                    builder.bind_recipe::<Self>(#fn_ident)
                }
            }
        }
    };
    Ok(quote! {
        #func
        #vis struct #ty_ident;
        #decl_impls
        #supply
        impl ::worth_query_decl::__macro::WorthDeclaration for #ty_ident {
            type Kind = ::worth_query_decl::lowering::Producer;
            type Binding = ::worth_query_decl::__macro::HostBound;
            const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                ::worth_query_decl::__macro::ProgramEntry::Producer(
                    <Self as ::worth_query_decl::lowering::WorthProducer>::PRODUCER
                );
        }
        #auto_install
    })
}

/// `#[worth_query_host::approval_case(name = "...", reads(...))]`
pub(crate) fn approval_case(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let func: ItemFn = syn::parse(item)?;
    let fn_ident = &func.sig.ident;
    let vis = &func.vis;
    let mut attrs = parse_attr_args(attr, fn_ident.span())?;
    let ty_ident = struct_ident(&mut attrs, fn_ident)?;
    let args: Vec<&Type> = func
        .sig
        .inputs
        .iter()
        .map(fn_arg_type)
        .collect::<Result<_>>()?;
    let [confined_ty, subject_arg, action_arg] = args.as_slice() else {
        return Err(Error::new(
            fn_ident.span(),
            "an approval_case fn takes `(r: &Reads<'_, Program, Case>, subject: EntityRef<Subject>, input: &Action)`",
        ));
    };
    let subject_ty = infer_subject(subject_arg)?;
    let action_ty = strip_ref(action_arg).clone();
    let (ok_ty, _) = unwrap_result(&func.sig.output)?;
    let program_ty = infer_confined_program(confined_ty)?;
    let (output_ty, returns_case_output) =
        match extract_generic_args(ok_ty, "CaseOutput").as_deref() {
            Some([inner]) => ((*inner).clone(), true),
            _ => (ok_ty.clone(), false),
        };

    let mut extra = Vec::new();
    if !attrs.has("subject") {
        extra.push(quote!(subject = #subject_ty));
    }
    if !attrs.has("output") {
        extra.push(quote!(output = #output_ty));
    }
    let raw_attr = attrs.into_tokens();
    let synthetic: syn::DeriveInput = syn::parse_quote! {
        #[worth(#raw_attr #(, #extra)*)]
        #vis struct #ty_ident;
    };
    let decl_impls = crate::producer::approval(synthetic)?;
    let body = if returns_case_output {
        quote!(#fn_ident(r, subject, input))
    } else {
        quote!(::core::result::Result::Ok(r.case(#fn_ident(r, subject, input)?)))
    };
    let auto_install = if is_generic_param(&func, &program_ty) {
        let generics = &func.sig.generics;
        let where_clause = &func.sig.generics.where_clause;
        quote! {
            impl #generics ::worth_query_open::AutoInstall<#program_ty> for #ty_ident #where_clause {
                fn install(builder: ::worth_query_open::HomeBuilder<#program_ty>) -> ::worth_query_open::HomeBuilder<#program_ty> {
                    builder.bind_case::<#action_ty>(|r, subject, input| { #body })
                }
            }
        }
    } else {
        quote! {
            impl ::worth_query_open::AutoInstall<#program_ty> for #ty_ident {
                fn install(builder: ::worth_query_open::HomeBuilder<#program_ty>) -> ::worth_query_open::HomeBuilder<#program_ty> {
                    builder.bind_case::<#action_ty>(|r, subject, input| { #body })
                }
            }
        }
    };
    Ok(quote! {
        #func
        #vis struct #ty_ident;
        #decl_impls
        impl ::worth_query_decl::__macro::CaseBinding for #ty_ident {
            type Binding = ::worth_query_decl::__macro::CaseBound<#ty_ident>;
        }
        #auto_install
    })
}
