//! Unified flat `worth_program! { declare: [...] }` and `worth_part! { declare: [...] }`.
//! Every type dispatches through `WorthDeclaration::Kind`, `Binding`, and `ENTRY`.

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::parse::{ParseStream, Parser};
use syn::{Error, Ident, Result, Type};

const LISTS: [&str; 21] = [
    "settled",
    "path_producers",
    "pair_producers",
    "entities",
    "records",
    "relations",
    "reaches",
    "folds",
    "topological_ranks",
    "actions",
    "queries",
    "producers",
    "indexes",
    "reductions",
    "rules",
    "abilities",
    "branches",
    "policies",
    "naming",
    "observed",
    "effects",
];

/// How many entries each level of the type-level list holds, as
/// `worth_query_decl::__macro::Place` counts them.
const WIDTH: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Whole,
    Part,
}

impl Kind {
    pub(crate) fn imports(self) -> &'static str {
        match self {
            Self::Whole => "parts",
            Self::Part => "uses",
        }
    }
}

mod expose;
mod parse;
mod resources;
use parse::Program;
use resources::emit_resources;

/// `types` in tuples of [`WIDTH`], at least one, the last filled with `()`.
fn sixteens(mut types: Vec<TokenStream>) -> Vec<TokenStream> {
    types.resize(types.len().max(1).next_multiple_of(WIDTH), quote!(()));
    types.chunks(WIDTH).map(|row| quote!((#(#row),*))).collect()
}

/// The same bounded lookup locates declarations and scopes.
pub(crate) fn position(at: usize) -> TokenStream {
    let (block, row, entry) = (at / WIDTH / WIDTH, at / WIDTH % WIDTH, at % WIDTH);
    quote!(::worth_query_decl::__macro::Place<#block, #row, #entry>)
}

pub(crate) fn table(mut entries: Vec<TokenStream>, span: Span) -> Result<TokenStream> {
    if entries.len() > WIDTH * WIDTH * WIDTH {
        return Err(Error::new(span, "a scope lists at most 4096 entries"));
    }
    for _level in 0..3 {
        entries = sixteens(entries);
    }
    Ok(quote!(#(#entries)*))
}

fn declarations(
    scope: &Ident,
    kind: Kind,
    declared: &[Type],
    span: Span,
) -> Result<(TokenStream, TokenStream)> {
    let (params, target) = match kind {
        Kind::Part => (
            quote!(<__WorthScope: ::worth_query_decl::lowering::Contains<#scope>>),
            quote!(__WorthScope),
        ),
        Kind::Whole => (quote!(), quote!(#scope)),
    };
    let places = declared.iter().enumerate().map(|(at, ty)| {
        let place = position(at);
        quote! {
            impl #params ::worth_query_decl::__macro::ListedIn<
                #target,
                <#ty as ::worth_query_decl::__macro::WorthDeclaration>::Kind,
            > for #ty {
                type Part = #scope;
                type At = #place;
            }
        }
    });
    let entries = declared.iter().map(|ty| {
        quote! {
            ::worth_query_decl::__macro::Listing<
                <#ty as ::worth_query_decl::__macro::WorthDeclaration>::Kind,
                #ty,
                <#ty as ::worth_query_decl::__macro::WorthDeclaration>::Binding,
            >
        }
    });
    Ok((quote!(#(#places)*), table(entries.collect(), span)?))
}

fn members(scope: &Ident, imports: &[Type], span: Span) -> Result<(TokenStream, TokenStream)> {
    let members = imports.iter().enumerate().map(|(at, part)| {
        let place = position(at + 1);
        quote! {
            impl ::worth_query_decl::__macro::PartAt<#part> for #scope {
                type At = #place;
            }
        }
    });
    let members_list: Vec<_> = std::iter::once(quote!(::worth_query_decl::__macro::Member<#scope>))
        .chain(
            imports
                .iter()
                .map(|part| quote!(::worth_query_decl::__macro::Member<#part>)),
        )
        .collect();
    let parts = if members_list.len() <= 2 {
        quote!((((#(#members_list,)*),),))
    } else {
        table(members_list, span)?
    };
    let locations = quote! {
        #(#members)*
        const _: () = {
            const fn part<M: ::worth_query_decl::lowering::WorthPart>() {}
            #(part::<#imports>();)*
        };
    };
    Ok((locations, parts))
}

/// Collect one bucket of `ProgramParts` at `const` time from `ENTRIES`.
fn collect_bucket(field: &str) -> TokenStream {
    let f = Ident::new(field, Span::call_site());
    let entries = if field == "policies" {
        quote!(POLICIES)
    } else {
        quote!(ENTRIES)
    };
    let count = Ident::new(&format!("count_{field}"), Span::call_site());
    let collect = Ident::new(&format!("collect_{field}"), Span::call_site());
    quote! {
        .#f({
            const N: usize = ::worth_query_decl::__macro::#count(#entries);
            match &const { ::worth_query_decl::__macro::#collect::<N>(#entries) } {
                ::core::option::Option::Some(items) => items,
                ::core::option::Option::None => &[],
            }
        })
    }
}

/// Each list is concatenated in program order followed by direct items.
fn flatten(parts: &[Type]) -> TokenStream {
    if parts.is_empty() {
        return quote!(OWN);
    }
    let fields = LISTS.map(|name| {
        let field = Ident::new(name, Span::call_site());
        quote! {
            #field: {
                const N: usize = OWN.#field.len() #(+ <#parts as ::worth_query_decl::lowering::ProgramScope>::OWN.#field.len())*;
                match &const { ::worth_query_decl::lowering::ProgramParts::concat::<_, N>(&[
                    #(<#parts as ::worth_query_decl::lowering::ProgramScope>::OWN.#field,)* OWN.#field,
                ]) } {
                    ::core::option::Option::Some(items) => items,
                    ::core::option::Option::None => &[],
                }
            }
        }
    });
    quote!(::worth_query_decl::lowering::ProgramParts { #(#fields),* })
}

pub(crate) fn expand(input: proc_macro::TokenStream, kind: Kind) -> Result<TokenStream> {
    let parser = |input: ParseStream<'_>| Program::parse(input, kind);
    let Program {
        vis,
        ident,
        name,
        version,
        imports,
        declared,
        resources,
        floors,
        authorization,
        face_of,
        exposures,
        span,
    } = parser.parse(input)?;

    let surfaces = exposures
        .iter()
        .map(|e| e.emit(&vis, &ident, &declared, !imports.is_empty()))
        .collect::<Result<Vec<_>>>()?;
    let (places, listed) = declarations(&ident, kind, &declared, span)?;
    let (locations, parts) = members(&ident, &imports, span)?;

    if let Some(behind) = face_of {
        let whole = quote!(<#behind as ::worth_query_decl::WorthProgram>);
        let behind_scope = quote!(<#behind as ::worth_query_decl::lowering::ProgramScope>);
        let (res_scope, res_impls) = emit_resources(&ident, &resources, kind);
        return Ok(quote! {
            #places
            #locations
            #vis struct #ident;
        #(#surfaces)*
            impl ::worth_query_decl::lowering::ProgramScope for #ident {
                type Kind = ::worth_query_decl::__macro::ScopeKind<true>;
                const OWN: ::worth_query_decl::lowering::ProgramParts = #whole::PARTS;
                fn register_reductions<V: ::worth_query_decl::lowering::ReductionRegistry>(registry: &mut V) {
                    #behind_scope::register_reductions(registry);
                }
                fn register_folds<V: ::worth_query_decl::lowering::FoldRegistry>(registry: &mut V) {
                    #behind_scope::register_folds(registry);
                }
                type Declared = #listed;
                type Parts = #parts;
                #res_scope
            }
            #res_impls
            const _: () = {
                const fn _same_resources<T>(_: ::core::marker::PhantomData<(T, T)>) {}
                _same_resources::<#behind_scope::Resources>(::core::marker::PhantomData::<(
                    <#ident as ::worth_query_decl::lowering::ProgramScope>::Resources,
                    #behind_scope::Resources,
                )>);
            };
            impl ::worth_query_decl::lowering::FaceOf<::worth_query_decl::lowering::Behind<#behind>> for #ident {}
            impl ::worth_query_decl::WorthProgram for #ident {
                const NAME: &'static str = #whole::NAME;
                const VERSION: u16 = #whole::VERSION;
                fn authorization() -> ::worth_query_decl::BranchAuthorization {
                    #whole::authorization()
                }
            }
        });
    }

    let (res_scope, res_impls) = emit_resources(&ident, &resources, kind);
    let floor_entries = floors.iter().map(|(index, rule_name)| {
        quote!({
            const fn declared<P: ::worth_query_decl::lowering::Declares<::worth_query_decl::lowering::Reduction, #index>>() {}
            declared::<#ident>();
            ::worth_query_decl::__macro::ProgramEntry::Rule(
                ::worth_query_decl::lowering::RuleDecl::nonnegative::<#index>(#rule_name)
            )
        })
    });
    let buckets = LISTS.iter().map(|name| {
        if *name!="actions"{return collect_bucket(name);}
        quote!{.actions({
            const DIRECT:usize=::worth_query_decl::__macro::count_actions(ENTRIES);
            const ITEMS:&[::worth_query_decl::lowering::ActionDecl]=match &const {::worth_query_decl::__macro::collect_actions::<DIRECT>(ENTRIES)} {Some(items)=>items,None=>&[]};
            const N:usize=DIRECT #(+ <#declared as ::worth_query_decl::__macro::WorthDeclaration>::EDITS.len())*;
            match &const {::worth_query_decl::lowering::ProgramParts::concat::<_,N>(&[ITEMS,#(<#declared as ::worth_query_decl::__macro::WorthDeclaration>::EDITS,)*])} {Some(items)=>items,None=>&[]}
        })}
    });
    let whole = kind == Kind::Whole;
    let included = if whole { imports.as_slice() } else { &[] };
    let scope = quote! {
        #places
        #locations
        #vis struct #ident;
        #(#surfaces)*
        impl ::worth_query_decl::lowering::ProgramScope for #ident {
            type Kind = ::worth_query_decl::__macro::ScopeKind<#whole>;
            fn register_reductions<V: ::worth_query_decl::lowering::ReductionRegistry>(registry: &mut V) {
                #(<#included as ::worth_query_decl::lowering::ProgramScope>::register_reductions(registry);)*
                #(<#declared as ::worth_query_decl::__macro::WorthDeclaration>::register_reduction(registry);)*
            }
            fn register_folds<V: ::worth_query_decl::lowering::FoldRegistry>(registry: &mut V) {
                #(<#included as ::worth_query_decl::lowering::ProgramScope>::register_folds(registry);)*
                #(<#declared as ::worth_query_decl::__macro::WorthDeclaration>::register_fold(registry);)*
            }
            const OWN: ::worth_query_decl::lowering::ProgramParts = {
                const ENTRIES: &[::worth_query_decl::__macro::ProgramEntry] = &[
                    #(<#declared as ::worth_query_decl::__macro::WorthDeclaration>::ENTRY,)*
                    #(#floor_entries,)*
                ];
                const POLICIES: &[::worth_query_decl::__macro::ProgramEntry] = &[
                    #(<#declared as ::worth_query_decl::__macro::WorthDeclaration>::ENTRY,
                      <#declared as ::worth_query_decl::__macro::WorthDeclaration>::REFERENCE_POLICY,)*
                ];
                ::worth_query_decl::lowering::ProgramParts::new()
                    #(#buckets)*
            };
            type Declared = #listed;
            type Parts = #parts;
            #res_scope
        }
        #res_impls
    };
    if kind == Kind::Part {
        return Ok(quote! {
            #scope
            impl ::worth_query_decl::lowering::WorthPart for #ident {}
        });
    }
    let name = name.ok_or_else(|| {
        Error::new(
            span,
            "worth_program! needs `name: \"acme.ledger\"`: the program name is persisted, so it is explicit",
        )
    })?;
    let version = match version {
        Some(version) => quote!(#version),
        None => quote!(1),
    };
    let authorization = authorization.ok_or_else(|| {
        Error::new(
            span,
            "worth_program! needs `authorization: BranchAuthorization::all_from(...)`: a program declares its authorization explicitly",
        )
    })?;
    let flat = flatten(&imports);
    Ok(quote! {
        #scope
        impl ::worth_query_decl::WorthProgram for #ident {
            const NAME: &'static str = #name;
            const VERSION: u16 = #version;
            const PARTS: ::worth_query_decl::lowering::ProgramParts = {
                const OWN: ::worth_query_decl::lowering::ProgramParts =
                    <#ident as ::worth_query_decl::lowering::ProgramScope>::OWN;
                #flat
            };
            fn authorization() -> ::worth_query_decl::BranchAuthorization {
                #authorization
            }
        }
        const _: () = {
            ::worth_query_decl::lowering::AbilitySetDecl::check_program(
                <#ident as ::worth_query_decl::WorthProgram>::PARTS.abilities,
            );
        };
    })
}
