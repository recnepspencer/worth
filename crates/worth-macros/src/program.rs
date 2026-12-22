//! `worth_program!`: one flat list of everything a program declares, and
//! how its branches are authorized.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{quote, ToTokens};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{bracketed, Error, Ident, LitInt, LitStr, Result, Token, Type, Visibility};

const LISTS: [&str; 14] = [
    "entities",
    "records",
    "relations",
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

/// How many entries each level of the type-level list holds, as
/// `worth_query_decl::Place` counts them.
const WIDTH: usize = 16;

/// One listed type. A `priv` one is less visible than the program, so the
/// program's public list of types leaves its name out.
#[derive(Clone)]
struct Listed {
    unnamed: bool,
    ty: Type,
}

impl Parse for Listed {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        Ok(Self {
            unnamed: input.parse::<Option<Token![priv]>>()?.is_some(),
            ty: input.parse()?,
        })
    }
}

impl ToTokens for Listed {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.ty.to_tokens(tokens);
    }
}

enum Rule {
    Rows(Listed),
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
    vis: Visibility,
    ident: Ident,
    name: Option<LitStr>,
    version: Option<LitInt>,
    lists: Vec<(Ident, Vec<Listed>)>,
    authorization: Option<TokenStream>,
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
            vis,
            ident,
            name: None,
            version: None,
            lists: Vec::new(),
            authorization: None,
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
                "name" | "version" | "authorization" => return Err(repeated()),
                list if LISTS.contains(&list) => {
                    if program.lists.iter().any(|(seen, _)| *seen == key) {
                        return Err(repeated());
                    }
                    let content;
                    bracketed!(content in input);
                    let types = if key == "rules" {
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
                        Punctuated::<Listed, Token![,]>::parse_terminated(&content)?
                            .into_iter()
                            .collect()
                    };
                    program.lists.push((key, types));
                }
                _ => {
                    return Err(Error::new(
                        key.span(),
                        format!("unknown key `{key}`; worth_program! accepts name, version, {}, authorization", LISTS.join(", ")),
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(program)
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

/// What the program's list calls `listed`.
fn named(listed: &Listed) -> TokenStream {
    match listed.unnamed {
        true => quote!(::worth_query_decl::Unnamed),
        false => listed.to_token_stream(),
    }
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
    declared: &[(Ident, &Listed)],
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
        let named = named(ty);
        let unnamed = ty
            .unnamed
            .then(|| quote!(impl ::worth_query_decl::CratePrivate for #ty {}));
        quote! {
            #unnamed
            impl ::worth_query_decl::Listed<::worth_query_decl::#kind, #ty> for #program {
                type At = ::worth_query_decl::Place<#block, #row, #entry>;
                type Named = #named;
            }
        }
    });
    let mut listed = declared
        .iter()
        .map(|(kind, ty)| {
            let named = named(ty);
            quote!(::worth_query_decl::Listing<::worth_query_decl::#kind, #named>)
        })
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
        authorization,
        span,
    } = program;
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
    let list = |key: &str| {
        lists
            .iter()
            .find(|(seen, _)| seen == key)
            .map_or(&[][..], |(_, types)| types.as_slice())
    };
    let entities = list("entities");
    let records = list("records");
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
    let declared: Vec<(Ident, &Listed)> = [
        ("Entity", entities),
        ("Record", records),
        ("Relation", relations),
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
                .entities(&[#(<#entities as ::worth_query_decl::WorthEntity>::ENTITY),*])
                .records(&[#(<#records as ::worth_query_decl::WorthRecord>::RECORD),*])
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
                .naming(&[#(<#naming as ::worth_query_decl::WorthNamingScheme>::SCHEME),*]);
            type Declared = #listed;
            fn authorization() -> ::worth_query_decl::BranchAuthorization {
                #authorization
            }
        }
    })
}
