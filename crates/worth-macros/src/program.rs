//! `worth_program!`: one flat list of everything a program declares, and
//! how its branches are authorized.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{bracketed, Error, Ident, LitInt, LitStr, Result, Token, Type, Visibility};

const LISTS: [&str; 19] = [
    "settled",
    "path_producers",
    "pair_producers",
    "entities",
    "records",
    "relations",
    "reaches",
    "topological_ranks",
    "actions",
    "queries",
    "producers",
    "indexes",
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

pub(crate) struct Program {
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

impl Parse for Program {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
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
            match key.to_string().as_str() {
                "name" if program.name.is_none() => program.name = Some(input.parse()?),
                "version" if program.version.is_none() => program.version = Some(input.parse()?),
                "authorization" if program.authorization.is_none() => {
                    program.authorization = Some(expression(input)?)
                }
                "face_of" if program.face_of.is_none() => program.face_of = Some(input.parse()?),
                "name" | "version" | "authorization" | "face_of" => return Err(repeated()),
                list if LISTS.contains(&list) => {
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
                        format!("unknown key `{key}`; worth_program! accepts name, version, face_of, {}, authorization", LISTS.join(", ")),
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

/// The place of every declaration of `program`, and the list they are
/// places in.
fn place(
    program: &Ident,
    declared: &[(Ident, &Type)],
    span: Span,
) -> Result<(TokenStream, TokenStream)> {
    if declared.len() > WIDTH * WIDTH * WIDTH {
        return Err(Error::new(
            span,
            "a program lists at most 4096 declarations",
        ));
    }
    let places = declared.iter().enumerate().map(|(at, (kind, ty))| {
        let (block, row, entry) = (at / WIDTH / WIDTH, at / WIDTH % WIDTH, at % WIDTH);
        quote! {
            impl ::worth_query_decl::Listed<::worth_query_decl::#kind, #ty> for #program {
                type At = ::worth_query_decl::Place<#block, #row, #entry>;
            }
        }
    });
    let mut listed = declared
        .iter()
        .map(|(kind, ty)| quote!(::worth_query_decl::Listing<::worth_query_decl::#kind, #ty>))
        .collect();
    for _level in 0..3 {
        listed = sixteens(listed);
    }
    Ok((quote!(#(#places)*), quote!(#(#listed)*)))
}

pub(crate) fn expand(program: Program) -> Result<TokenStream> {
    let Program {
        vis,
        ident,
        name,
        version,
        lists,
        rules: declarations,
        topological_ranks,
        authorization,
        face_of,
        span,
    } = program;
    let list = |key: &str| {
        lists
            .iter()
            .find(|(seen, _)| seen == key)
            .map_or(&[][..], |(_, types)| types.as_slice())
    };
    let settled = list("settled");
    let path_producers = list("path_producers");
    let pair_producers = list("pair_producers");
    let entities = list("entities");
    let records = list("records");
    let reaches = list("reaches");
    let relations = list("relations");
    let actions = list("actions");
    let queries = list("queries");
    let producers = list("producers");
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
    let program = &ident;
    let declared: Vec<(Ident, &Type)> = [
        ("Settled", settled),
        ("PathProducer", path_producers),
        ("PairProducer", pair_producers),
        ("Entity", entities),
        ("Record", records),
        ("Relation", relations),
        ("Reach", reaches),
        ("Action", actions),
        ("Query", queries),
        ("Producer", producers),
        ("Index", indexes),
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
    let (places, listed) = place(program, &declared, span)?;
    if let Some(behind) = face_of {
        let whole = quote!(<#behind as ::worth_query_decl::WorthProgram>);
        return Ok(quote! {
            #places
            #vis struct #ident;
            impl ::worth_query_decl::FaceOf<::worth_query_decl::Behind<#behind>> for #ident {}
            impl ::worth_query_decl::WorthProgram for #ident {
                const NAME: &'static str = #whole::NAME;
                const VERSION: u16 = #whole::VERSION;
                const PARTS: ::worth_query_decl::ProgramParts = #whole::PARTS;
                type Declared = #listed;
                fn authorization() -> ::worth_query_decl::BranchAuthorization {
                    #whole::authorization()
                }
            }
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
    let entries = declarations.iter().map(|rule| match rule {
        Rule::Rows(ty) => quote!(::worth_query_decl::RuleDecl::of::<#ty>()),
        Rule::Floor(index, name) => quote!({
            const fn declared<P: ::worth_query_decl::Declares<::worth_query_decl::Index, #index>>() {}
            declared::<#ident>();
            ::worth_query_decl::RuleDecl::nonnegative::<#index>(#name)
        }),
    });
    Ok(quote! {
        #places
        const _: () = ::worth_query_decl::AbilitySetDecl::check_program(
            &[#(<#abilities as ::worth_query_decl::WorthAbilities>::ABILITIES),*],
        );
        #vis struct #ident;
        impl ::worth_query_decl::WorthProgram for #ident {
            const NAME: &'static str = #name;
            const VERSION: u16 = #version;
            const PARTS: ::worth_query_decl::ProgramParts = ::worth_query_decl::ProgramParts::new()
                .settled(&[#(<#settled as ::worth_query_decl::WorthSettledRow>::SETTLED),*])
                .path_producers(&[#(<#path_producers as ::worth_query_decl::WorthPathProducer>::PATHS),*])
                .pair_producers(&[#(<#pair_producers as ::worth_query_decl::WorthPairProducer>::PAIRS),*])
                .entities(&[#(<#entities as ::worth_query_decl::WorthEntity>::ENTITY),*])
                .records(&[#(<#records as ::worth_query_decl::WorthRecord>::RECORD),*])
                .topological_ranks(&[#topological_ranks])
                .reaches(&[#(<#reaches as ::worth_query_decl::WorthReach>::REACH),*])
                .relations(&[#(<#relations as ::worth_query_decl::WorthRelation>::RELATION),*])
                .actions(&[#(<#actions as ::worth_query_decl::WorthAction>::ACTION),*])
                .queries(&[#(<#queries as ::worth_query_decl::WorthQuery>::QUERY),*])
                .producers(&[#(<#producers as ::worth_query_decl::WorthProducer>::PRODUCER),*])
                .indexes(&[#(<#indexes as ::worth_query_decl::WorthIndex>::INDEX),*])
                .rules(&[#(#entries),*])
                .abilities(&[#(<#abilities as ::worth_query_decl::WorthAbilities>::ABILITIES),*])
                .branches(&[#(<#branches as ::worth_query_decl::WorthBranch>::RULE),*])
                .policies(&[#(<#policies as ::worth_query_decl::WorthBranchPolicy>::POLICY),*])
                .observed(&[#(::worth_query_decl::ObservedChannelDecl::of::<#observed>()),*])
                .naming(&[#(<#naming as ::worth_query_decl::WorthNamingScheme>::SCHEME),*])
                .effects(&[#(::worth_query_decl::EffectDecl::of::<#effects>()),*]);
            type Declared = #listed;
            fn authorization() -> ::worth_query_decl::BranchAuthorization {
                #authorization
            }
        }
    })
}
