//! Function reads and the cursors emitted by native entity declarations.
use crate::fields::{constant, named_fields};
use crate::host_attrs::extract_generic_args;
use crate::rules::{parse_attr_args, snake_to_pascal};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{DeriveInput, Error, FnArg, ItemFn, Pat, Result, ReturnType, Type};

pub(crate) fn read(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let mut f: ItemFn = syn::parse(item)?;
    let sig = &f.sig;
    let ident = &sig.ident;
    let vis = &f.vis;
    let mut attrs = parse_attr_args(attr, ident.span())?;
    let name = attrs.name("shop.order_page")?;
    attrs.finish("name")?;
    if !sig.generics.params.is_empty() || sig.asyncness.is_some() {
        return Err(Error::new_spanned(
            sig,
            "a read is a synchronous function without generic parameters",
        ));
    }
    let mut args = sig.inputs.iter();
    let Some(FnArg::Typed(first)) = args.next() else {
        return Err(Error::new_spanned(sig, "a read starts with r: &Reads"));
    };
    if !matches!(&*first.ty, Type::Reference(r) if r.mutability.is_none() &&
        matches!(&*r.elem,Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident=="Reads" && s.arguments.is_empty())))
    {
        return Err(Error::new_spanned(first, "a read starts with r: &Reads"));
    }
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
    Ok(quote! {
        #f
        #vis struct #request {#(#fields),*}
        impl<__Program> ::worth_query_host::Read<__Program> for #request
        where __Program: ::worth_query_decl::lowering::ProgramScope {
            type Output=#out;
            const NAME:&'static str=#name;
            fn run(self,reads:&::worth_query_host::Reads<'_>)->::worth_query_host::Answer<Self::Output>{
                #ident(reads,#(self.#names),*)
            }
        }
    })
}

pub(crate) fn entity(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> Result<TokenStream> {
    let input: DeriveInput = syn::parse(item)?;
    let args = TokenStream::from(attr);
    let vis = &input.vis;
    let ident = &input.ident;
    let cursor = format_ident!("{ident}Cursor");
    let mut getters = Vec::new();
    for field in named_fields(&input, "entity")? {
        if field.attrs.has("answer") || field.attrs.has("evidence") {
            continue;
        }
        let name = field.ident;
        let handle = constant(&name);
        let access = field.vis;
        let ty = field.ty;
        let target =
            extract_generic_args(&ty, "EntityRef").or_else(|| extract_generic_args(&ty, "Ref"));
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
        #[derive(::worth_query_decl::WorthEntity)]
        #[worth(#args)]
        #input
        #[derive(Clone, Copy)]
        #vis struct #cursor<'r>(::worth_query_host::CursorAt<'r,#ident>);
        impl ::worth_query_host::CursorEntity for #ident {
            type Cursor<'r>=#cursor<'r>;
            fn cursor<'r>(at: ::worth_query_host::CursorAt<'r,Self>)->Self::Cursor<'r>{ #cursor(at) }
        }
        impl<'r> #cursor<'r>{
            #vis fn reference(self)->::worth_query_decl::EntityRef<#ident>{self.0.reference()}
            #(#getters)*
        }
    })
}
