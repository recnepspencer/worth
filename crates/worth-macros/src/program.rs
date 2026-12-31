//! Program and part declarations share the same lists and membership proof.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::quote;
use syn::parse::{Parse, ParseStream};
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

mod expand;
pub(crate) use expand::expand;
