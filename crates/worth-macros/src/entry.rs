use proc_macro::TokenStream;
use quote::quote;
use syn::DeriveInput;

pub(crate) fn emit(result: syn::Result<proc_macro2::TokenStream>) -> TokenStream {
    result.unwrap_or_else(syn::Error::into_compile_error).into()
}

pub(crate) fn plain(
    input: TokenStream,
    expand: fn(DeriveInput) -> syn::Result<proc_macro2::TokenStream>,
) -> TokenStream {
    match syn::parse::<DeriveInput>(input) {
        Ok(input) => emit(expand(input)),
        Err(err) => err.into_compile_error().into(),
    }
}

pub(crate) fn declared_with(
    input: TokenStream,
    kind: proc_macro2::TokenStream,
    entry: proc_macro2::TokenStream,
    extra: proc_macro2::TokenStream,
    expand: impl FnOnce(DeriveInput) -> syn::Result<proc_macro2::TokenStream>,
) -> TokenStream {
    let input = match syn::parse::<DeriveInput>(input) {
        Ok(input) => input,
        Err(err) => return err.into_compile_error().into(),
    };
    let ident = input.ident.clone();
    emit(expand(input).map(|tokens| {
        quote! {
            #tokens
            impl ::worth_query_decl::__macro::WorthDeclaration for #ident {
                type Kind = ::worth_query_decl::lowering::#kind;
                type Binding = ::worth_query_decl::__macro::ManualBound;
                const ENTRY: ::worth_query_decl::__macro::ProgramEntry = #entry;
                #extra
            }
        }
    }))
}

pub(crate) fn declared(
    input: TokenStream,
    kind: proc_macro2::TokenStream,
    entry: proc_macro2::TokenStream,
    expand: impl FnOnce(DeriveInput) -> syn::Result<proc_macro2::TokenStream>,
) -> TokenStream {
    declared_with(input, kind, entry, proc_macro2::TokenStream::new(), expand)
}

pub(crate) fn declared_assoc(
    input: TokenStream,
    kind: &str,
    trait_name: &str,
    assoc: &str,
    expand: impl FnOnce(DeriveInput) -> syn::Result<proc_macro2::TokenStream>,
) -> TokenStream {
    let k = syn::Ident::new(kind, proc_macro2::Span::call_site());
    let t = syn::Ident::new(trait_name, proc_macro2::Span::call_site());
    let a = syn::Ident::new(assoc, proc_macro2::Span::call_site());
    declared_with(
        input,
        quote!(#k),
        quote!(::worth_query_decl::__macro::ProgramEntry::#k(
            <Self as ::worth_query_decl::lowering::#t>::#a
        )),
        if trait_name == "WorthProducer" {
            producer_refusal()
        } else {
            proc_macro2::TokenStream::new()
        },
        expand,
    )
}

pub(crate) fn declared_of(
    input: TokenStream,
    kind: &str,
    decl_ty: &str,
    expand: impl FnOnce(DeriveInput) -> syn::Result<proc_macro2::TokenStream>,
) -> TokenStream {
    let k = syn::Ident::new(kind, proc_macro2::Span::call_site());
    let d = syn::Ident::new(decl_ty, proc_macro2::Span::call_site());
    declared(
        input,
        quote!(#k),
        quote!(::worth_query_decl::__macro::ProgramEntry::#k(
            ::worth_query_decl::lowering::#d::of::<Self>()
        )),
        expand,
    )
}

pub(crate) fn producer_refusal() -> proc_macro2::TokenStream {
    quote! {
        fn read_refusal<R: ::worth_query_decl::__macro::RefusalReader>(reader:&R)->::core::option::Option<::std::string::String>{
            reader.read::<Self>()
        }
    }
}
