//! Function reads and the cursors emitted by native entity declarations.
use crate::attr::Attrs;
use crate::fields::snake_to_pascal;
use crate::fields::{constant, named_fields};
use crate::host_attrs::extract_generic_args;
use crate::rules::parse_attr_args;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    DeriveInput, Error, FnArg, ImplItem, ItemFn, ItemImpl, ItemStruct, Meta, Pat, Result,
    ReturnType, Type,
};

pub(crate) fn read(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let mut f: ItemFn = syn::parse(item)?;
    let sig = &mut f.sig;
    let ident = &sig.ident;
    let vis = &f.vis;
    let mut attrs = parse_attr_args(attr, ident.span())?;
    let name = attrs.name("shop.order_page")?;
    let program = attrs
        .take("program")?
        .map(|entry| entry.path().cloned())
        .transpose()?;
    let version = attrs.version()?;
    attrs.finish("name, program, version")?;
    if !sig.generics.params.is_empty() || sig.asyncness.is_some() {
        return Err(Error::new_spanned(
            sig,
            "a read is a synchronous function without generic parameters",
        ));
    }
    let mut args = sig.inputs.iter_mut();
    let Some(FnArg::Typed(first)) = args.next() else {
        return Err(Error::new_spanned(sig, "a read starts with r: &Reads"));
    };
    if !matches!(&*first.ty, Type::Reference(r) if r.mutability.is_none() &&
        matches!(&*r.elem,Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident=="Reads" && s.arguments.is_empty())))
    {
        return Err(Error::new_spanned(first, "a read starts with r: &Reads"));
    }
    let scope = program
        .clone()
        .unwrap_or_else(|| syn::parse_quote!(__Program));
    if let Type::Reference(reference) = first.ty.as_mut() {
        let reads = &reference.elem;
        reference.elem = syn::parse_quote!(#reads<'_,#scope>);
    }
    let mut membership = Vec::new();
    let mut fields = Vec::new();
    let mut names = Vec::new();
    for arg in args {
        let FnArg::Typed(a) = arg else {
            return Err(Error::new_spanned(arg, "expected a named argument"));
        };
        let Pat::Ident(p) = &*a.pat else {
            return Err(Error::new_spanned(arg, "expected a named argument"));
        };
        let field = &p.ident;
        let ty = &a.ty;
        if let Some([entity]) = extract_generic_args(ty, "EntityRef").as_deref() {
            membership.push(quote!(::worth_query_decl::lowering::Declares<::worth_query_decl::lowering::Entity,#entity>));
        }
        fields.push(quote!(pub #field:#ty));
        names.push(field);
    }
    let ReturnType::Type(_, ty) = &sig.output else {
        return Err(Error::new_spanned(sig, "return Answer<T>"));
    };
    let output = extract_generic_args(ty, "Answer");
    let Some([out]) = output.as_deref() else {
        return Err(Error::new_spanned(ty, "return Answer<T>"));
    };
    let request = snake_to_pascal(ident);
    f.block.stmts.insert(
        0,
        syn::parse_quote!(
            #[allow(unused_imports)]
            use ::worth_query_host::Disclose as _;
        ),
    );
    let shape: DeriveInput = syn::parse_quote!(#vis struct #request {#(#fields),*});
    let mut operands = named_fields(&shape, "read")?;
    let row = crate::fields::emit_row(
        &request,
        &name,
        version,
        &mut operands,
        crate::fields::RowMode::Action,
    )?;
    let codec = crate::binary::slot_codec(&shape, &operands, &name, version);
    let generics = if program.is_none() {
        sig.generics.params.push(syn::parse_quote!(__Program: ::worth_query_decl::lowering::ProgramScope #(+ #membership)*));
        quote!(<__Program: ::worth_query_decl::lowering::ProgramScope #(+ #membership)* + ::worth_query_decl::lowering::Declares<::worth_query_decl::lowering::Producer,#request>>)
    } else {
        quote!()
    };
    let installed = program.as_ref().map(|program|quote!(
        where #program: ::worth_query_decl::lowering::Declares<::worth_query_decl::lowering::Producer,#request> #(+ #membership)*
    ));
    let out = (**out).clone();
    let ident = ident.clone();
    let names = names.into_iter().cloned().collect::<Vec<_>>();
    Ok(quote! {
        #f
        #[derive(Clone)]
        #vis struct #request {#(#fields),*}
        #row #codec
        impl ::worth_query_decl::lowering::WorthQuestion for #request {}
        impl ::worth_query_decl::lowering::WorthProducer for #request {
            type Output=#out;
            type Refusal=::worth_query_decl::lowering::NoRefusal;
            const PRODUCER: ::worth_query_decl::lowering::ProducerDecl =
                ::worth_query_decl::lowering::ProducerDecl::new::<#out>(#name,#version).question::<Self>();
        }
        impl ::worth_query_decl::lowering::QuestionSpec for #request { type Question=Self; }
        impl ::worth_query_decl::__macro::WorthDeclaration for #request {
            type Kind = ::worth_query_decl::lowering::Producer;
            type Binding = ::worth_query_decl::__macro::ReadBound;
            const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                ::worth_query_decl::__macro::ProgramEntry::Producer(<Self as ::worth_query_decl::lowering::WorthProducer>::PRODUCER);
        }
        impl #generics ::worth_query_host::Read<#scope> for #request #installed {
            fn run(&self,reads:&::worth_query_host::Reads<'_,#scope>)->::worth_query_host::Answer<Self::Output>{
                #ident(reads,#(self.#names.clone()),*)
            }
        }
    })
}

pub(crate) fn entity(input: DeriveInput) -> Result<TokenStream> {
    let cursor = entity_cursor(&input)?;
    let schema = crate::schema::derive(input)?;
    Ok(quote!(#schema #cursor))
}

fn entity_cursor(input: &DeriveInput) -> Result<TokenStream> {
    let vis = &input.vis;
    let ident = &input.ident;
    let cursor = format_ident!("{ident}Cursor");
    let mut getters = Vec::new();
    for field in named_fields(input, "entity")? {
        if field.attrs.has("answer") || field.attrs.has("evidence") {
            continue;
        }
        let name = field.ident;
        let handle = constant(&name);
        let access = field.vis;
        let ty = field.ty;
        if field.attrs.has("follows") {
            let resolved = format_ident!("{name}_followed");
            let args = extract_generic_args(&ty, "FollowRef");
            let Some([target]) = args.as_deref() else {
                return Err(Error::new_spanned(
                    ty,
                    "a followed field requires FollowRef<T>",
                ));
            };
            getters.push(quote! {
                #access fn #resolved(self) -> ::worth_query_host::Answer<::worth_query_host::Followed<::worth_query_decl::EntityRef<#target>>> {
                    self.0.followed(#ident::#handle)
                }
            });
        }
        let target = extract_generic_args(&ty, "EntityRef");
        let (out, body) = if let Some([target]) = target.as_deref() {
            (
                quote!(<#target as ::worth_query_host::CursorEntity>::Cursor<'r>),
                quote!(self.0.follow(#ident::#handle)),
            )
        } else {
            (quote!(#ty), quote!(self.0.get(#ident::#handle)))
        };
        getters.push(quote! {
            #access fn #name(self)->::worth_query_host::Answer<#out>{ #body }
        });
    }
    Ok(quote! {
        #[derive(Clone, Copy)]
        #vis struct #cursor<'r>(::worth_query_host::CursorAt<'r,#ident>);
        impl ::worth_query_host::CursorEntity for #ident {
            type Cursor<'r>=#cursor<'r>;
            fn cursor<'r>(at: ::worth_query_host::CursorAt<'r,Self>)->Self::Cursor<'r>{ #cursor(at) }
        }
        impl<'r> #cursor<'r>{
            #vis fn reference(self)->::worth_query_decl::EntityRef<#ident>{self.0.reference()}
            #vis fn current<A: ::worth_query_decl::lowering::WorthAnswer<Subject=#ident>>(self)->::worth_query_host::Answer<Option<A::Value>>{
                self.0.current::<A>()
            }
            #(#getters)*
        }
    })
}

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
    let mut resources: Vec<Type> = Vec::new();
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
                .is_some_and(|s| s.ident == "action" || s.ident == "settle")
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
        let settlement = list
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident == "settle");
        let tokens = list.tokens;
        let mut args = Attrs::parse(&[syn::parse_quote!(#[worth(#tokens)])], f.sig.ident.span())?;
        let id = match args.take("as")? {
            Some(entry) => entry.path()?.clone(),
            None => crate::fields::snake_to_pascal(&f.sig.ident).into(),
        };
        declarations.push(id);
        if settlement {
            handlers.extend(quote!(#[::worth_query_host::settle(#tokens)] #f));
            continue;
        }
        if let Some(entry) = args.take("with")? {
            for resource in entry.types()? {
                if !resources
                    .iter()
                    .any(|ty| quote!(#ty).to_string() == quote!(#resource).to_string())
                {
                    resources.push(resource.clone());
                }
            }
        }
        let Some(FnArg::Typed(draft)) = f.sig.inputs.first() else {
            return Err(Error::new(
                f.sig.ident.span(),
                "an action starts with a Draft or Tx parameter",
            ));
        };
        let program = crate::host_attrs::infer_draft_program(&draft.ty)?;
        let project =
            (quote!(#program).to_string() == quote!(#ty).to_string()).then(|| quote!(part,));
        handlers.extend(quote!(#[::worth_query_host::action(#project #tokens)] #f));
    }
    Ok(quote! {
        ::worth_query_decl::worth_part!{pub struct #ty; resources:[#(#resources),*], uses:[#(#uses),*], declare:[#(#declarations),*]}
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
