use proc_macro::TokenStream;
use proc_macro2::{Group, TokenTree};
use quote::quote;
use syn::DeriveInput;

pub(crate) fn emit(result: syn::Result<proc_macro2::TokenStream>) -> TokenStream {
    let tokens = result.unwrap_or_else(syn::Error::into_compile_error);
    // Only the platform and its kernel courts compile against the lower crates.
    // Cargo gives a trybuild fixture its owning package's name plus "-tests".
    let package = std::env::var("CARGO_PKG_NAME").unwrap_or_default();
    match package.strip_suffix("-tests").unwrap_or(&package) {
        "worth-macros"
        | "worth-query-decl"
        | "worth-query-settle"
        | "worth-query-runtime"
        | "worth-query-host"
        | "worth-query-open"
        | "worth-query-ops"
        | "worth-http"
        | "worth-net"
        | "worth-jobs"
        | "worth-sso"
        | "worth-devtools"
        | "dst-court"
        | "composed-program-court"
        | "signal-perf-court"
        | "part-model"
        | "part-assembly"
        | "cad-model"
        | "cad-assembly"
        | "pick-parts" => tokens.into(),
        _ => qualify(tokens).into(),
    }
}

// Keep spans (including quote_spanned! field diagnostics) and literal contents intact.
// Only crate paths have the leading double colon used by our emitters.
fn qualify(tokens: proc_macro2::TokenStream) -> proc_macro2::TokenStream {
    let mut out = proc_macro2::TokenStream::new();
    let mut colons = 0;
    let mut private = false;
    for token in tokens {
        let in_private = private;
        if let TokenTree::Ident(id) = &token {
            private = id == "__private";
        }
        match token {
            TokenTree::Group(group) => {
                let mut nested = Group::new(group.delimiter(), qualify(group.stream()));
                nested.set_span(group.span());
                out.extend([TokenTree::Group(nested)]);
            }
            TokenTree::Ident(id)
                if !in_private
                    && colons >= 2
                    && matches!(
                        id.to_string().as_str(),
                        "worth_query_decl"
                            | "worth_query_host"
                            | "worth_query_open"
                            | "worth_http"
                            | "worth_jobs"
                    ) =>
            {
                out.extend(quote!(worth::__private::#id));
            }
            TokenTree::Punct(ref p) if p.as_char() == ':' => {
                colons += 1;
                out.extend([token]);
                continue;
            }
            TokenTree::Ident(_) | TokenTree::Punct(_) | TokenTree::Literal(_) => {
                out.extend([token])
            }
        }
        colons = 0;
    }
    out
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
    let extra = (kind == "Relation").then(||quote!(const EDITS:&'static [::worth_query_decl::lowering::ActionDecl]=<Self as ::worth_query_decl::lowering::#t>::EDITS;));
    declared_with(
        input,
        quote!(#k),
        quote!(::worth_query_decl::__macro::ProgramEntry::#k(
            <Self as ::worth_query_decl::lowering::#t>::#a
        )),
        quote!(#extra),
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
