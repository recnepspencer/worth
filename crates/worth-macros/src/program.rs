//! Program and part declarations share the same lists and membership proof.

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

/// Lists that belong to the whole program: a public face shows none.
const UNLISTED: [&str; 4] = ["abilities", "branches", "policies", "topological_ranks"];

/// How many entries each level of the type-level list holds, as
/// `worth_query_decl::__macro::Place` counts them.
const WIDTH: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Whole,
    Part,
}

impl Kind {
    fn imports(self) -> &'static str {
        match self {
            Self::Whole => "parts",
            Self::Part => "uses",
        }
    }
}

mod parse;
use parse::{Program, Rule};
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

/// The local declaration owns the generic implementation. A concrete
/// program can also list types imported from another crate.
fn declarations(
    scope: &Ident,
    kind: Kind,
    declared: &[(Ident, &Type)],
    span: Span,
) -> Result<(TokenStream, TokenStream)> {
    let (params, target) = match kind {
        Kind::Part => (
            quote!(<__WorthScope: ::worth_query_decl::Contains<#scope>>),
            quote!(__WorthScope),
        ),
        Kind::Whole => (quote!(), quote!(#scope)),
    };
    let declarations = declared.iter().enumerate().map(|(at, (marker, ty))| {
        let place = position(at);
        quote! {
            impl #params ::worth_query_decl::__macro::ListedIn<#target, ::worth_query_decl::#marker> for #ty {
                type Part = #scope;
                type At = #place;
            }
        }
    });
    let entries = declared
        .iter()
        .map(|(marker, ty)| quote!(::worth_query_decl::__macro::Listing<::worth_query_decl::#marker, #ty>));
    Ok((quote!(#(#declarations)*), table(entries.collect(), span)?))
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
    // Flat programs and parts with one dependency need no padding.
    let parts = if members_list.len() <= 2 {
        quote!((((#(#members_list,)*),),))
    } else {
        table(members_list, span)?
    };
    let locations = quote! {
        #(#members)*
        const _: () = {
            const fn part<M: ::worth_query_decl::WorthPart>() {}
            #(part::<#imports>();)*
        };
    };
    Ok((locations, parts))
}

/// Each list is concatenated in program order followed by direct items.
/// The resulting slices have static storage just like a flat declaration.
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
        lists,
        rules: rule_declarations,
        topological_ranks,
        authorization,
        face_of,
        span,
    } = parser.parse(input)?;
    let list = |key: &str| {
        lists
            .iter()
            .find(|(seen, _)| seen == key)
            .map_or(&[][..], |(_, types)| types.as_slice())
    };
    let imports = list(kind.imports());
    let settled = list("settled");
    let path_producers = list("path_producers");
    let pair_producers = list("pair_producers");
    let entities = list("entities");
    let records = list("records");
    let folds = list("folds");
    let reaches = list("reaches");
    let relations = list("relations");
    let actions = list("actions");
    let queries = list("queries");
    let producers = list("producers");
    let recipes = list("recipes");
    let reductions = list("reductions");
    let indexes = list("indexes");
    let rules = list("rules");
    let abilities = list("abilities");
    let branches = list("branches");
    let policies = list("policies");
    let naming = list("naming");
    let observed = list("observed");
    let effects = list("effects");
    // Each list declares its own kind: a type listed in one list never
    // stands in for another kind it also implements.
    let declared: Vec<(Ident, &Type)> = [
        ("Settled", settled),
        ("PathProducer", path_producers),
        ("PairProducer", pair_producers),
        ("Entity", entities),
        ("Record", records),
        ("Relation", relations),
        ("Reach", reaches),
        ("Fold", folds),
        ("Action", actions),
        ("Query", queries),
        ("Producer", producers),
        ("Producer", recipes),
        ("Index", indexes),
        ("Reduction", reductions),
        ("Rule", rules),
        ("Naming", naming),
        ("Observed", observed),
        ("Effect", effects),
    ]
    .into_iter()
    .flat_map(|(kind, types)| {
        let kind = Ident::new(kind, Span::call_site());
        types.iter().map(move |ty| (kind.clone(), ty))
    })
    .collect();
    let (places, listed) = declarations(&ident, kind, &declared, span)?;
    let (locations, parts) = members(&ident, imports, span)?;
    let placements = lists.iter().flat_map(|(key, types)| {
        let expected = syn::LitByteStr::new(key.to_string().as_bytes(), key.span());
        types.iter().map(move |ty| {
            use syn::spanned::Spanned;
            let at = ty.span().resolved_at(Span::call_site());
            let check = quote::quote_spanned! {at=>
                ::core::assert!(::core::matches!(list.as_bytes(), #expected), "{}", hint);
            };
            quote! {
                const _: () = {
                    use ::worth_query_decl::__macro::Unmarked as _;
                    if let ::core::option::Option::Some((list, hint)) =
                        ::worth_query_decl::__macro::Placement::<#ty>::HINT
                    {
                        #check
                    }
                };
            }
        })
    });
    let locations = quote! {
        #locations
        #(#placements)*
        const _: () = {
            const fn producer<T: ::worth_query_decl::SettledProducer>() {}
            const fn recipe<T: ::worth_query_decl::WorthRecipe>() {}
            #(producer::<#producers>();)*
            #(recipe::<#recipes>();)*
        };
    };
    if let Some(behind) = face_of {
        let whole = quote!(<#behind as ::worth_query_decl::WorthProgram>);
        return Ok(quote! {
            #places
            #locations
            #vis struct #ident;
            impl ::worth_query_decl::lowering::ProgramScope for #ident {
                type Kind = ::worth_query_decl::__macro::ScopeKind<true>;
                const OWN: ::worth_query_decl::lowering::ProgramParts = #whole::PARTS;
                fn register_reductions<V: ::worth_query_decl::lowering::ReductionRegistry>(registry:&mut V) {
                    <#behind as ::worth_query_decl::lowering::ProgramScope>::register_reductions(registry);
                }
                fn register_folds<V: ::worth_query_decl::lowering::FoldRegistry>(registry:&mut V) {
                    <#behind as ::worth_query_decl::lowering::ProgramScope>::register_folds(registry);
                }
                type Declared = #listed;
                type Parts = #parts;
            }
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
    let entries = rule_declarations.iter().map(|rule| match rule {
        Rule::Rows(ty) => quote!(::worth_query_decl::lowering::RuleDecl::of::<#ty>()),
        Rule::Floor(index, name) => quote!({
            const fn declared<P: ::worth_query_decl::Declares<::worth_query_decl::Reduction, #index>>() {}
            declared::<#ident>();
            ::worth_query_decl::lowering::RuleDecl::nonnegative::<#index>(#name)
        }),
    });
    let whole = kind == Kind::Whole;
    let included = if whole { imports } else { &[] };
    let scope = quote! {
        #places
        #locations
        #vis struct #ident;
        impl ::worth_query_decl::lowering::ProgramScope for #ident {
            type Kind = ::worth_query_decl::__macro::ScopeKind<#whole>;
            fn register_reductions<V: ::worth_query_decl::lowering::ReductionRegistry>(registry:&mut V) {
                #(<#included as ::worth_query_decl::lowering::ProgramScope>::register_reductions(registry);)*
                #(registry.register::<#reductions>();)*
            }
            fn register_folds<V: ::worth_query_decl::lowering::FoldRegistry>(registry:&mut V) {
                #(<#included as ::worth_query_decl::lowering::ProgramScope>::register_folds(registry);)*
                #(registry.register::<#folds>();)*
            }
            const OWN: ::worth_query_decl::lowering::ProgramParts = ::worth_query_decl::lowering::ProgramParts::new()
                .reductions(&[#(::worth_query_decl::lowering::ReductionDecl::of::<#reductions>()),*])
                .settled(&[#(<#settled as ::worth_query_decl::WorthSettledRow>::SETTLED),*])
                .path_producers(&[#(<#path_producers as ::worth_query_decl::WorthPathProducer>::PATHS),*])
                .pair_producers(&[#(<#pair_producers as ::worth_query_decl::WorthPairProducer>::PAIRS),*])
                .entities(&[#(<#entities as ::worth_query_decl::WorthEntity>::ENTITY),*])
                .records(&[#(<#records as ::worth_query_decl::WorthRecord>::RECORD),*])
                .topological_ranks(&[#topological_ranks])
                .folds(&[#(<#folds as ::worth_query_decl::WorthFold>::FOLD),*])
                .reaches(&[#(<#reaches as ::worth_query_decl::WorthReach>::REACH),*])
                .relations(&[#(<#relations as ::worth_query_decl::WorthRelation>::RELATION),*])
                .actions(&[#(<#actions as ::worth_query_decl::WorthAction>::ACTION),*])
                .queries(&[#(<#queries as ::worth_query_decl::WorthQuery>::QUERY),*])
                .producers(&[#(<#producers as ::worth_query_decl::WorthProducer>::PRODUCER,)* #(<#recipes as ::worth_query_decl::WorthProducer>::PRODUCER,)*])
                .indexes(&[#(<#indexes as ::worth_query_decl::WorthIndex>::INDEX),*])
                .rules(&[#(#entries),*])
                .abilities(&[#(<#abilities as ::worth_query_decl::WorthAbilities>::ABILITIES),*])
                .branches(&[#(<#branches as ::worth_query_decl::WorthBranch>::RULE),*])
                .policies(&[#(<#policies as ::worth_query_decl::WorthBranchPolicy>::POLICY),*])
                .observed(&[#(::worth_query_decl::lowering::ObservedChannelDecl::of::<#observed>()),*])
                .naming(&[#(<#naming as ::worth_query_decl::WorthNamingScheme>::SCHEME),*])
                .effects(&[#(::worth_query_decl::lowering::EffectDecl::of::<#effects>()),*]);
            type Declared = #listed;
            type Parts = #parts;
        }
    };
    if kind == Kind::Part {
        return Ok(quote! {
            #scope
            impl ::worth_query_decl::WorthPart for #ident {}
        });
    }
    let name = name.ok_or_else(|| {
        Error::new(span, "worth_program! needs `name: \"acme.ledger\"`: the program name is persisted, so it is explicit")
    })?;
    let authorization = authorization.ok_or_else(|| {
        Error::new(
            span,
            "worth_program! needs `authorization: <BranchAuthorization>`, e.g. `authorization: BranchAuthorization::all_from(RebacPolicy::new())`: every program states how reads, writes and merges of its branches are authorized",
        )
    })?;
    let version = version.map_or(quote!(1u16), |version| quote!(#version));
    let flat = flatten(imports);
    Ok(quote! {
        #scope
        const _: () = ::worth_query_decl::lowering::AbilitySetDecl::check_program(
            <#ident as ::worth_query_decl::WorthProgram>::PARTS.abilities,
        );
        impl ::worth_query_decl::WorthProgram for #ident {
            const NAME: &'static str = #name;
            const VERSION: u16 = #version;
            const PARTS: ::worth_query_decl::lowering::ProgramParts = {
                const OWN: ::worth_query_decl::lowering::ProgramParts = <#ident as ::worth_query_decl::lowering::ProgramScope>::OWN;
                #flat
            };
            fn authorization() -> ::worth_query_decl::BranchAuthorization {
                #authorization
            }
        }
    })
}
