//! HTTP is an explicit surface of a program. Unexposed declarations never
//! acquire an HTTP dependency or a route.
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use std::collections::BTreeSet;
use syn::{braced, parse::ParseStream, Error, Ident, LitStr, Result, Token, Type, Visibility};

pub(super) struct Exposure {
    name: Ident,
    pin: Option<LitStr>,
    routes: Vec<Route>,
}
struct Route {
    read: bool,
    ty: Ident,
    path: LitStr,
    params: Vec<String>,
}

impl Exposure {
    pub(super) fn parse(input: ParseStream<'_>) -> Result<Self> {
        let name = input.parse()?;
        let at: Ident = input.parse()?;
        if at != "at" {
            return Err(Error::new(
                at.span(),
                "expected `at` before the HTTP base path",
            ));
        }
        let prefix: LitStr = input.parse()?;
        let base = prefix.value();
        if !base.starts_with('/')
            || base.contains(['{', '}', '?', '#', '*'])
            || base.contains("//")
            || base.contains('\\')
            || base.split('/').any(|s| matches!(s, "." | ".."))
            || !base.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(Error::new(
                prefix.span(),
                "expected an absolute literal HTTP base path",
            ));
        }
        let pin = if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
            let key: Ident = input.parse()?;
            if key != "contract" {
                return Err(Error::new(
                    key.span(),
                    "expected contract = \"path/to/contract.json\"",
                ));
            }
            input.parse::<Token![=]>()?;
            Some(input.parse()?)
        } else {
            None
        };
        let content;
        braced!(content in input);
        let mut routes = Vec::new();
        let mut paths = BTreeSet::new();
        while !content.is_empty() {
            let verb: Ident = content.parse()?;
            let read = match verb.to_string().as_str() {
                "read" | "watch" => true,
                "act" => false,
                _ => return Err(Error::new(verb.span(), "expected `read` or `act`")),
            };
            let ty = content.parse()?;
            content.parse::<Token![=>]>()?;
            let literal: LitStr = content.parse()?;
            let relative = literal.value();
            let mut params = Vec::new();
            let mut shape = Vec::new();
            for part in relative.split('/') {
                if let Some(key) = part.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
                    if syn::parse_str::<Ident>(key).is_err() || params.iter().any(|p| p == key) {
                        return Err(Error::new(
                            literal.span(),
                            format!("invalid or duplicate path parameter `{key}`"),
                        ));
                    }
                    params.push(key.to_owned());
                    shape.push("{}");
                } else if matches!(part, "" | "." | "..")
                    || part.contains(['{', '}', '?', '#', '*', '\\'])
                    || !part.bytes().all(|b| b.is_ascii_graphic())
                {
                    return Err(Error::new(
                        literal.span(),
                        "expected a relative path with whole {parameter} segments",
                    ));
                } else {
                    shape.push(part);
                }
            }
            if !paths.insert(shape.join("/")) {
                return Err(Error::new(
                    literal.span(),
                    format!("duplicate exposed route path `{relative}`"),
                ));
            }
            let path = LitStr::new(
                &format!("{}/{relative}", base.trim_end_matches('/')),
                literal.span(),
            );
            routes.push(Route {
                read,
                ty,
                path,
                params,
            });
            if !content.is_empty() {
                content.parse::<Token![,]>()?;
            }
        }
        Ok(Self { name, pin, routes })
    }

    pub(super) fn emit(
        &self,
        vis: &Visibility,
        program: &Ident,
        declared: &[Type],
        parts: bool,
    ) -> Result<TokenStream> {
        let name = &self.name;
        let surface = (name != program).then(|| quote!(#vis struct #name;));
        let validate = match &self.pin {
            Some(file) => quote! {
                routes.client_contract()?.check_pin(include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/",#file)))?;
            },
            None => quote!(routes.client_contract()?;),
        };
        let mut mounts = TokenStream::new();
        for Route {
            read,
            ty,
            path,
            params,
        } in &self.routes
        {
            let listed = declared.iter().any(|item| {
                matches!(item, Type::Path(t) if t.path.segments.last().is_some_and(|s| s.ident == *ty))
            });
            if !parts && !listed && *read {
                let role = if *read { "read" } else { "action" };
                return Err(Error::new(
                    ty.span(),
                    format!(
                        "undeclared {role} `{ty}`; add it to declare: [...] before exposing it"
                    ),
                ));
            }
            let action = quote!(<#ty as ::worth_query_decl::lowering::WorthAction>::ACTION);
            for key in params {
                let found = if *read {
                    quote!(::worth_http::ReadRoute::<<#ty as ::worth_query_decl::__macro::WorthDeclaration>::Kind>::parameter::<#ty>(#key))
                } else {
                    quote!({
                        let mut fields=#action.field_decls();
                        let mut found=false;
                        while let [f,rest @ ..]=fields {
                            if ::worth_http::path_parameter_eq(f.wire_name(),#key) {found=true;break;}
                            fields=rest;
                        }
                        found
                    })
                };
                let message =
                    format!("unbound path parameter `{{{key}}}`: {ty} has no `{key}` input");
                mounts.extend(quote_spanned! {path.span()=>
                    const _: () = {
                        let found=#found;
                        ::core::assert!(found,"{}",#message);
                    };
                });
            }
            mounts.extend(if *read {
                quote_spanned!(ty.span()=> ::worth_http::ReadRoute::<<#ty as ::worth_query_decl::__macro::WorthDeclaration>::Kind>::mount::<#program,#ty>(&mut routes,#path)?;)
            } else {
                quote_spanned! {ty.span()=>
                    ::worth_http::ActionRoute::<
                        {#action.is_reviewed()}, {#action.approval_rule().is_some()}
                    >::mount::<#program,#ty>(&mut routes,#path)?;
                }
            });
        }
        Ok(quote! {
            #surface
            impl #name {
                pub fn router()->::core::result::Result<::worth_http::WorthHttpRouter<#program>,::worth_http::Error>{
                    let mut routes=::worth_http::WorthHttpRouter::<#program>::new();
                    #mounts
                    #validate
                    ::core::result::Result::Ok(routes)
                }
                pub fn wire_contract()->::core::result::Result<::std::string::String,::worth_http::Error>{
                    ::core::result::Result::Ok(Self::router()?.client_contract()?.wire_contract())
                }
                pub fn openapi()->::core::result::Result<::std::string::String,::worth_http::Error>{
                    ::core::result::Result::Ok(Self::router()?.client_contract()?.openapi())
                }
                pub fn typescript()->::core::result::Result<::worth_http::ClientBundle,::worth_http::Error>{
                    Self::router()?.client_contract()?.plan(::worth_http::ClientTarget::TypeScript)
                }
            }
        })
    }
}
