//! Rust expressions and types retain their original spans.
use super::{Kind, LISTS, UNLISTED};
use proc_macro2::Span;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{bracketed, Error, Expr, Ident, LitInt, LitStr, Result, Token, Type, Visibility};

pub(super) enum Rule {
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

pub(super) struct Program {
    pub(super) rules: Vec<Rule>,
    pub(super) topological_ranks: Punctuated<Expr, Token![,]>,
    pub(super) vis: Visibility,
    pub(super) ident: Ident,
    pub(super) name: Option<LitStr>,
    pub(super) version: Option<LitInt>,
    pub(super) lists: Vec<(Ident, Vec<Type>)>,
    pub(super) authorization: Option<Expr>,
    /// The program this one is the public face of.
    pub(super) face_of: Option<Type>,
    pub(super) span: Span,
}

impl Program {
    pub(super) fn parse(input: ParseStream<'_>, kind: Kind) -> Result<Self> {
        let span = input.span();
        let vis = input.parse()?;
        input.parse::<Token![struct]>()?;
        let ident = input.parse()?;
        input.parse::<Token![;]>()?;
        let mut program = Self {
            rules: Vec::new(),
            topological_ranks: Punctuated::new(),
            vis,
            ident,
            name: None,
            version: None,
            lists: Vec::new(),
            authorization: None,
            face_of: None,
            span,
        };
        let mut seen = std::collections::BTreeSet::new();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            input.parse::<Token![:]>()?;
            let repeated = || Error::new(key.span(), format!("`{key}` is given twice"));
            let name = key.to_string();
            let list =
                LISTS.contains(&name.as_str()) || name == "recipes" || name == kind.imports();
            if kind == Kind::Part && !list {
                return Err(Error::new(
                    key.span(),
                    format!(
                        "unknown key `{key}`; worth_part! accepts uses, recipes, {}",
                        LISTS.join(", ")
                    ),
                ));
            }
            match name.as_str() {
                "name" if program.name.is_none() => program.name = Some(input.parse()?),
                "version" if program.version.is_none() => program.version = Some(input.parse()?),
                "authorization" if program.authorization.is_none() => {
                    program.authorization = Some(input.parse()?)
                }
                "face_of" if program.face_of.is_none() => program.face_of = Some(input.parse()?),
                "name" | "version" | "authorization" | "face_of" => return Err(repeated()),
                _ if list => {
                    if program.lists.iter().any(|(seen, _)| *seen == key) {
                        return Err(repeated());
                    }
                    let content;
                    bracketed!(content in input);
                    let types: Vec<Type> = if key == "topological_ranks" {
                        program.topological_ranks = Punctuated::parse_terminated(&content)?;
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
                    for ty in &types {
                        if !seen.insert(quote!(#ty).to_string()) {
                            return Err(Error::new_spanned(
                                ty,
                                format!("duplicate declaration in {key}: remove this second entry"),
                            ));
                        }
                    }
                    program.lists.push((key, types));
                }
                _ => {
                    return Err(Error::new(
                        key.span(),
                        format!("unknown key `{key}`; worth_program! accepts name, version, face_of, parts, recipes, {}, authorization", LISTS.join(", ")),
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
