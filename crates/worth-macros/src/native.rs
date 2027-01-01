//! Declaration attributes use the same lowering and membership tables as derives.
use crate::{attr::Attrs, rules::parse_attr_args};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, ImplItem, ItemImpl, ItemStruct, Meta, Result};

pub(crate) fn part(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let block: ItemImpl = syn::parse(item)?;
    let ty = block.self_ty;
    let mut attrs = parse_attr_args(attr, block.impl_token.span)?;
    let uses = attrs.optional_names("uses")?;
    let mut declarations = Vec::new();
    for group in [
        "entities",
        "relations",
        "questions",
        "queries",
        "actions",
        "producers",
        "rules",
        "records",
        "indexes",
        "reductions",
        "effects",
        "policies",
        "branches",
        "abilities",
        "naming",
        "reaches",
        "folds",
    ] {
        declarations.extend(attrs.optional_names(group)?);
    }
    attrs.finish("entities, relations, questions, queries, actions, producers, uses")?;
    let mut handlers = TokenStream::new();
    let mut others = Vec::new();
    for method in block.items {
        let ImplItem::Fn(mut f) = method else {
            others.push(method);
            continue;
        };
        let Some(at) = f.attrs.iter().position(|a| {
            a.path()
                .segments
                .last()
                .is_some_and(|s| s.ident == "action")
        }) else {
            others.push(ImplItem::Fn(f));
            continue;
        };
        let action = f.attrs.remove(at);
        let Meta::List(list) = action.meta else {
            return Err(Error::new(
                f.sig.ident.span(),
                "declare action(name = ..., writes(...))",
            ));
        };
        let tokens = list.tokens;
        let mut args = Attrs::parse(&[syn::parse_quote!(#[worth(#tokens)])], f.sig.ident.span())?;
        let id = match args.take("as")? {
            Some(entry) => entry.path()?.clone(),
            None => crate::rules::snake_to_pascal(&f.sig.ident).into(),
        };
        declarations.push(id);
        handlers.extend(quote!(#[::worth_query_host::action(part, #tokens)] #f));
    }
    Ok(quote! {
        ::worth_query_decl::worth_part!{pub struct #ty; uses:[#(#uses),*], declare:[#(#declarations),*]}
        impl #ty { #(#others)* }
        #handlers
    })
}

pub(crate) fn role(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let role: ItemStruct = syn::parse(item)?;
    let ty = &role.ident;
    let mut attrs = parse_attr_args(attr, ty.span())?;
    let name = attrs.name("acme.buyer")?;
    let mut grants = Vec::new();
    let mut bounds = Vec::new();
    for entry in attrs.into_entries() {
        let target = &entry.path;
        let mut rights = entry.names()?;
        let delegable = rights.iter().any(|p| p.is_ident("delegable"));
        rights.retain(|p| !p.is_ident("delegable"));
        let permissions = crate::ability_expr::rights(&rights)?;
        let address = if target.is_ident("main") {
            quote!(::worth_query_host::GrantTarget::Branch(
                ::worth_query_host::MAIN
            ))
        } else if let Some(field) = role
            .fields
            .iter()
            .find(|f| f.ident.as_ref().is_some_and(|id| target.is_ident(id)))
        {
            let invalid =
                || Error::new_spanned(field, "a role target must be ScopeKey or EntityRef<Entity>");
            let syn::Type::Path(path) = &field.ty else {
                return Err(invalid());
            };
            let last = path.path.segments.last().ok_or_else(invalid)?;
            match (&last.arguments, last.ident.to_string().as_str()) {
                (syn::PathArguments::None, "ScopeKey") => {
                    quote!(::worth_query_host::GrantTarget::Scope(self.#target))
                }
                (syn::PathArguments::AngleBracketed(args), "EntityRef") => {
                    let entity = &args.args;
                    bounds.push(quote!(::worth_query_decl::lowering::Declares<::worth_query_decl::lowering::Entity,#entity>));
                    quote!(::worth_query_host::GrantTarget::Entity(self.#target.id()))
                }
                _ => return Err(invalid()),
            }
        } else {
            bounds.push(quote!(::worth_query_decl::lowering::Declares<::worth_query_decl::lowering::Entity,#target>));
            quote!(::worth_query_host::GrantTarget::Scope(<#target as ::worth_query_decl::lowering::WorthEntity>::placement_scope().unwrap_or(::worth_query_decl::ScopeKey::DEFAULT)))
        };
        grants.push(quote!(enroll(stringify!(#target),#address,#permissions,#delegable)?;));
    }
    if grants.is_empty() {
        return Err(Error::new(ty.span(), "a role names at least one grant"));
    }
    Ok(quote! {
        #role
        impl<P: ::worth_query_decl::WorthProgram #(+ #bounds)*> ::worth_query_host::Role<P> for #ty {
            const NAME:&'static str=#name;
            fn grants(&self,mut enroll:impl FnMut(&'static str,::worth_query_host::GrantTarget,::worth_query_decl::Rights,bool)->::core::result::Result<(),::worth_query_host::Error>)->::core::result::Result<(),::worth_query_host::Error>{
                #(#grants)* Ok(())
            }
        }
    })
}
