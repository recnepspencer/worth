//! A single-feature Home declaration expands through the ordinary program and schema macros.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{braced, bracketed, Ident, ImplItemFn, LitStr, Token, Type, Visibility};

use crate::facade_paths::{declaration, host};

mod keyword {
    syn::custom_keyword!(program);
    syn::custom_keyword!(owner);
    syn::custom_keyword!(identity);
    syn::custom_keyword!(members);
    syn::custom_keyword!(rules);
    syn::custom_keyword!(feature);
    syn::custom_keyword!(installable);
}

pub(crate) struct HomeProgram {
    visibility: Visibility,
    program: Ident,
    schema: Ident,
    owner: LitStr,
    identity: LitStr,
    members: Punctuated<Type, Token![,]>,
    rules: Type,
    feature: Ident,
    declarations: TokenStream,
    hooks: Vec<ImplItemFn>,
}

impl Parse for HomeProgram {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let visibility = input.parse()?;
        input.parse::<keyword::program>()?;
        let program = input.parse()?;
        input.parse::<Token![for]>()?;
        let schema = input.parse()?;
        let body;
        braced!(body in input);

        body.parse::<keyword::owner>()?;
        body.parse::<Token![:]>()?;
        let owner = body.parse()?;
        body.parse::<Token![,]>()?;
        body.parse::<keyword::identity>()?;
        body.parse::<Token![:]>()?;
        let identity = body.parse()?;
        body.parse::<Token![,]>()?;
        body.parse::<keyword::members>()?;
        body.parse::<Token![:]>()?;
        let members;
        bracketed!(members in body);
        let members = members.parse_terminated(Type::parse, Token![,])?;
        body.parse::<Token![,]>()?;
        body.parse::<keyword::rules>()?;
        body.parse::<Token![:]>()?;
        let rules = body.parse()?;
        body.parse::<Token![,]>()?;
        body.parse::<keyword::feature>()?;
        body.parse::<Token![:]>()?;
        let feature = body.parse()?;
        let declarations;
        braced!(declarations in body);
        let declarations = declarations.parse()?;
        if body.peek(Token![,]) {
            body.parse::<Token![,]>()?;
        }
        let mut hooks = Vec::new();
        if body.peek(keyword::installable) {
            body.parse::<keyword::installable>()?;
            body.parse::<Token![:]>()?;
            let implementation;
            braced!(implementation in body);
            while !implementation.is_empty() {
                hooks.push(implementation.parse()?);
            }
            if body.peek(Token![,]) {
                body.parse::<Token![,]>()?;
            }
        }
        if !body.is_empty() {
            return Err(body.error("expected the end of the Home program"));
        }
        Ok(Self {
            visibility,
            program,
            schema,
            owner,
            identity,
            members,
            rules,
            feature,
            declarations,
            hooks,
        })
    }
}

pub(crate) fn expand(home: HomeProgram) -> TokenStream {
    let HomeProgram {
        visibility,
        program,
        schema,
        owner,
        identity,
        members,
        rules,
        feature,
        declarations,
        hooks,
    } = home;
    let contribution = format_ident!("{program}Contribution");
    let definition = format_ident!("{program}Definition");
    let runtime = format_ident!("{program}Runtime");
    let decl = declaration();
    let host = host();
    quote! {
        #[derive(#decl::WorthQuerySchema)]
        #[worth_query(schema, owner = #owner, members(#contribution))]
        #visibility struct #schema;

        #host::worth_query_application_program! {
            #visibility program #program for #schema {
                identity: #identity,
                rules: #rules,
                contribution: #contribution {
                    identity: ::core::concat!(#identity, ".contribution"),
                    members: [#members],
                },
                feature: #feature => #definition / #runtime {
                    identity: ::core::concat!(#identity, ".feature"),
                    #declarations
                }
            }
        }

        impl ::worth_query_host::InstallableProgram for #program {
            type Schema = #schema;
            #(#hooks)*
        }
    }
}
