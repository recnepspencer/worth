//! `#[worth_query_host::admit(for = AnswerEntity)]`

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{ItemFn, Path, Result, Token};

use crate::fields::snake_to_pascal;

pub(crate) fn admit(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let func: ItemFn = syn::parse(item)?;
    let fn_ident = &func.sig.ident;
    let vis = &func.vis;
    let (answer_ty, custom_as) = parse_admit_args(attr)?;
    let ty_ident = custom_as.unwrap_or_else(|| snake_to_pascal(fn_ident));
    Ok(quote! {
        #func
        #vis struct #ty_ident;
        impl ::worth_query_decl::__macro::WorthDeclaration for #ty_ident {
            type Kind = ::worth_query_decl::lowering::Binding;
            type Binding = ::worth_query_decl::__macro::HostBound;
            const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                ::worth_query_decl::__macro::ProgramEntry::None;
        }
        impl<P> ::worth_query_open::AutoInstall<P> for #ty_ident
        where
            P: ::worth_query_decl::WorthProgram
                + ::worth_query_decl::lowering::Declares<::worth_query_decl::lowering::Entity, #answer_ty>,
        {
            fn install(builder: ::worth_query_open::HomeBuilder<P>) -> ::worth_query_open::HomeBuilder<P> {
                builder.bind_answer_check::<#answer_ty>(#fn_ident)
            }
        }
    })
}

fn parse_admit_args(attr: proc_macro::TokenStream) -> Result<(Path, Option<syn::Ident>)> {
    struct AdmitArgs {
        answer: Path,
        custom_as: Option<syn::Ident>,
    }
    impl Parse for AdmitArgs {
        fn parse(input: ParseStream<'_>) -> Result<Self> {
            let mut answer = None;
            let mut custom_as = None;
            while !input.is_empty() {
                if input.peek(Token![for]) {
                    input.parse::<Token![for]>()?;
                    input.parse::<Token![=]>()?;
                    answer = Some(input.parse()?);
                } else if input.peek(Token![as]) {
                    input.parse::<Token![as]>()?;
                    input.parse::<Token![=]>()?;
                    custom_as = Some(input.parse()?);
                } else {
                    return Err(
                        input.error("expected `for = AnswerEntity` (and optional `as = TypeName`)")
                    );
                }
                if !input.is_empty() {
                    input.parse::<Token![,]>()?;
                }
            }
            let answer = answer.ok_or_else(|| {
                input.error("`#[worth_query_host::admit]` requires `for = AnswerEntity`")
            })?;
            Ok(Self { answer, custom_as })
        }
    }
    let parsed: AdmitArgs = syn::parse(attr)?;
    Ok((parsed.answer, parsed.custom_as))
}
