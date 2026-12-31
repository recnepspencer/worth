//! Program and part declarations share the same lists and membership proof.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::quote;
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::{bracketed, Error, Ident, LitInt, LitStr, Result, Token, Type, Visibility};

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
/// `worth_query_decl::Place` counts them.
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

enum Rule {
    Rows(Type),
    Floor(Type, LitStr),
}

impl Parse for Rule {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        if input.peek(Ident)
            && input.peek2(syn::token::Paren)
            && input.fork().parse::<Ident>()? == "nonnegative"
        {
            input.parse::<Ident>()?;
            let args;
            syn::parenthesized!(args in input);
            let index = args.parse()?;
            args.parse::<Token![,]>()?;
            let name = args.parse()?;
            if !args.is_empty() {
                return Err(args.error("expected nonnegative(Index, \"rule.name\")"));
            }
            Ok(Self::Floor(index, name))
        } else {
            input.parse().map(Self::Rows)
        }
    }
}

struct Program {
    rules: Vec<Rule>,
    topological_ranks: TokenStream,
    vis: Visibility,
    ident: Ident,
    name: Option<LitStr>,
    version: Option<LitInt>,
    lists: Vec<(Ident, Vec<Type>)>,
    authorization: Option<TokenStream>,
    /// The program this one is the public face of.
    face_of: Option<Type>,
    span: Span,
}

impl Program {
    fn parse(input: ParseStream<'_>, kind: Kind) -> Result<Self> {
        let span = input.span();
        let vis = input.parse()?;
        input.parse::<Token![struct]>()?;
        let ident = input.parse()?;
        input.parse::<Token![;]>()?;
        let mut program = Self {
            rules: Vec::new(),
            topological_ranks: TokenStream::new(),
            vis,
            ident,
            name: None,
            version: None,
            lists: Vec::new(),
            authorization: None,
            face_of: None,
            span,
        };
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            input.parse::<Token![:]>()?;
            let repeated = || Error::new(key.span(), format!("`{key}` is given twice"));
            let name = key.to_string();
            let list = LISTS.contains(&name.as_str()) || name == kind.imports();
            if kind == Kind::Part && !list {
                return Err(Error::new(
                    key.span(),
                    format!(
                        "unknown key `{key}`; worth_part! accepts uses, {}",
                        LISTS.join(", ")
                    ),
                ));
            }
            match name.as_str() {
                "name" if program.name.is_none() => program.name = Some(input.parse()?),
                "version" if program.version.is_none() => program.version = Some(input.parse()?),
                "authorization" if program.authorization.is_none() => {
                    program.authorization = Some(expression(input)?)
                }
                "face_of" if program.face_of.is_none() => program.face_of = Some(input.parse()?),
                "name" | "version" | "authorization" | "face_of" => return Err(repeated()),
                _ if list => {
                    if program.lists.iter().any(|(seen, _)| *seen == key) {
                        return Err(repeated());
                    }
                    let content;
                    bracketed!(content in input);
                    let types = if key == "topological_ranks" {
                        program.topological_ranks = content.parse()?;
                        Vec::new()
                    } else if key == "rules" {
                        program.rules = Punctuated::<Rule, Token![,]>::parse_terminated(&content)?
                            .into_iter()
                            .collect();
                        program
                            .rules
                            .iter()
                            .filter_map(|rule| match rule {
                                Rule::Rows(ty) => Some(ty.clone()),
                                Rule::Floor(..) => None,
                            })
                            .collect()
                    } else {
                        Punctuated::<Type, Token![,]>::parse_terminated(&content)?
                            .into_iter()
                            .collect()
                    };
                    program.lists.push((key, types));
                }
                _ => {
                    return Err(Error::new(
                        key.span(),
                        format!("unknown key `{key}`; worth_program! accepts name, version, face_of, parts, {}, authorization", LISTS.join(", ")),
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        program.check_face()?;
        Ok(program)
    }
}

impl Program {
    /// A face repeats nothing the program behind it states for both.
    fn check_face(&self) -> Result<()> {
        let floor = |rule: &Rule| matches!(rule, Rule::Floor(..));
        let states_more = self.name.is_some()
            || self.version.is_some()
            || self.authorization.is_some()
            || self.rules.iter().any(floor)
            || self.lists.iter().any(|(key, _)| key == "parts")
            || (self.lists.iter()).any(|(key, _)| UNLISTED.iter().any(|list| key == list));
        match &self.face_of {
            Some(whole) if states_more => Err(Error::new_spanned(
                whole,
                "a `face_of` program only lists types the program behind it declares; that program states everything else",
            )),
            _ => Ok(()),
        }
    }
}

/// The tokens up to the next top-level comma: the authorization expression.
fn expression(input: ParseStream<'_>) -> Result<TokenStream> {
    let mut tokens = TokenStream::new();
    while !input.is_empty() && !input.peek(Token![,]) {
        tokens.extend([input.parse::<TokenTree>()?]);
    }
    if tokens.is_empty() {
        return Err(input.error("`authorization:` needs an expression"));
    }
    Ok(tokens)
}

/// `types` in tuples of [`WIDTH`], at least one, the last filled with `()`.
fn sixteens(mut types: Vec<TokenStream>) -> Vec<TokenStream> {
    types.resize(types.len().max(1).next_multiple_of(WIDTH), quote!(()));
    types.chunks(WIDTH).map(|row| quote!((#(#row),*))).collect()
}

/// The same bounded lookup locates declarations and scopes.
pub(crate) fn position(at: usize) -> TokenStream {
    let (block, row, entry) = (at / WIDTH / WIDTH, at / WIDTH % WIDTH, at % WIDTH);
    quote!(::worth_query_decl::Place<#block, #row, #entry>)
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
