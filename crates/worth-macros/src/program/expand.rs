use super::{
    position, quote, table, Error, Ident, Kind, ParseStream, Program, Result, Rule, Span,
    TokenStream, Type, LISTS,
};
use syn::parse::Parser;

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
            impl #params ::worth_query_decl::ListedIn<#target, ::worth_query_decl::#marker> for #ty {
                type Part = #scope;
                type At = #place;
            }
        }
    });
    let entries = declared
        .iter()
        .map(|(marker, ty)| quote!(::worth_query_decl::Listing<::worth_query_decl::#marker, #ty>));
    Ok((quote!(#(#declarations)*), table(entries.collect(), span)?))
}

fn members(scope: &Ident, imports: &[Type], span: Span) -> Result<(TokenStream, TokenStream)> {
    let members = imports.iter().enumerate().map(|(at, part)| {
        let place = position(at + 1);
        quote! {
            impl ::worth_query_decl::PartAt<#part> for #scope {
                type At = #place;
            }
        }
    });
    let members_list: Vec<_> = std::iter::once(quote!(::worth_query_decl::Member<#scope>))
        .chain(
            imports
                .iter()
                .map(|part| quote!(::worth_query_decl::Member<#part>)),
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
                const N: usize = OWN.#field.len() #(+ <#parts as ::worth_query_decl::ProgramScope>::OWN.#field.len())*;
                match &const { ::worth_query_decl::ProgramParts::concat::<_, N>(&[
                    #(<#parts as ::worth_query_decl::ProgramScope>::OWN.#field,)* OWN.#field,
                ]) } {
                    ::core::option::Option::Some(items) => items,
                    ::core::option::Option::None => &[],
                }
            }
        }
    });
    quote!(::worth_query_decl::ProgramParts { #(#fields),* })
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
    if let Some(behind) = face_of {
        let whole = quote!(<#behind as ::worth_query_decl::WorthProgram>);
        return Ok(quote! {
            #places
            #locations
            #vis struct #ident;
            impl ::worth_query_decl::ProgramScope for #ident {
                type Kind = ::worth_query_decl::ScopeKind<true>;
                const OWN: ::worth_query_decl::ProgramParts = #whole::PARTS;
                fn register_reductions<V: ::worth_query_decl::ReductionRegistry>(registry:&mut V) {
                    <#behind as ::worth_query_decl::ProgramScope>::register_reductions(registry);
                }
                fn register_folds<V: ::worth_query_decl::FoldRegistry>(registry:&mut V) {
                    <#behind as ::worth_query_decl::ProgramScope>::register_folds(registry);
                }
                type Declared = #listed;
                type Parts = #parts;
            }
            impl ::worth_query_decl::FaceOf<::worth_query_decl::Behind<#behind>> for #ident {}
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
        Rule::Rows(ty) => quote!(::worth_query_decl::RuleDecl::of::<#ty>()),
        Rule::Floor(index, name) => quote!({
            const fn declared<P: ::worth_query_decl::Declares<::worth_query_decl::Reduction, #index>>() {}
            declared::<#ident>();
            ::worth_query_decl::RuleDecl::nonnegative::<#index>(#name)
        }),
    });
    let whole = kind == Kind::Whole;
    let included = if whole { imports } else { &[] };
    let scope = quote! {
        #places
        #locations
        #vis struct #ident;
        impl ::worth_query_decl::ProgramScope for #ident {
            type Kind = ::worth_query_decl::ScopeKind<#whole>;
            fn register_reductions<V: ::worth_query_decl::ReductionRegistry>(registry:&mut V) {
                #(<#included as ::worth_query_decl::ProgramScope>::register_reductions(registry);)*
                #(registry.register::<#reductions>();)*
            }
            fn register_folds<V: ::worth_query_decl::FoldRegistry>(registry:&mut V) {
                #(<#included as ::worth_query_decl::ProgramScope>::register_folds(registry);)*
                #(registry.register::<#folds>();)*
            }
            const OWN: ::worth_query_decl::ProgramParts = ::worth_query_decl::ProgramParts {
                reductions: &[#(::worth_query_decl::ReductionDecl::of::<#reductions>()),*],
                settled: &[#(<#settled as ::worth_query_decl::WorthSettledRow>::SETTLED),*],
                path_producers: &[#(<#path_producers as ::worth_query_decl::WorthPathProducer>::PATHS),*],
                pair_producers: &[#(<#pair_producers as ::worth_query_decl::WorthPairProducer>::PAIRS),*],
                entities: &[#(<#entities as ::worth_query_decl::WorthEntity>::ENTITY),*],
                records: &[#(<#records as ::worth_query_decl::WorthRecord>::RECORD),*],
                topological_ranks: &[#topological_ranks],
                folds: &[#(<#folds as ::worth_query_decl::WorthFold>::FOLD),*],
                reaches: &[#(<#reaches as ::worth_query_decl::WorthReach>::REACH),*],
                relations: &[#(<#relations as ::worth_query_decl::WorthRelation>::RELATION),*],
                actions: &[#(<#actions as ::worth_query_decl::WorthAction>::ACTION),*],
                queries: &[#(<#queries as ::worth_query_decl::WorthQuery>::QUERY),*],
                producers: &[#(<#producers as ::worth_query_decl::WorthProducer>::PRODUCER),*],
                indexes: &[#(<#indexes as ::worth_query_decl::WorthIndex>::INDEX),*],
                rules: &[#(#entries),*],
                abilities: &[#(<#abilities as ::worth_query_decl::WorthAbilities>::ABILITIES),*],
                branches: &[#(<#branches as ::worth_query_decl::WorthBranch>::RULE),*],
                policies: &[#(<#policies as ::worth_query_decl::WorthBranchPolicy>::POLICY),*],
                observed: &[#(::worth_query_decl::ObservedChannelDecl::of::<#observed>()),*],
                naming: &[#(<#naming as ::worth_query_decl::WorthNamingScheme>::SCHEME),*],
                effects: &[#(::worth_query_decl::EffectDecl::of::<#effects>()),*],
            };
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
        const _: () = ::worth_query_decl::AbilitySetDecl::check_program(
            <#ident as ::worth_query_decl::WorthProgram>::PARTS.abilities,
        );
        impl ::worth_query_decl::WorthProgram for #ident {
            const NAME: &'static str = #name;
            const VERSION: u16 = #version;
            const PARTS: ::worth_query_decl::ProgramParts = {
                const OWN: ::worth_query_decl::ProgramParts = <#ident as ::worth_query_decl::ProgramScope>::OWN;
                #flat
            };
            fn authorization() -> ::worth_query_decl::BranchAuthorization {
                #authorization
            }
        }
    })
}
