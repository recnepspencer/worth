//! Parser for flat `worth_program! { declare: [...] }` and `worth_part! { declare: [...] }`.
//! Rust expressions and types retain their original spans.

use super::Kind;
use proc_macro2::Span;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{bracketed, Error, Expr, Ident, LitInt, LitStr, Result, Token, Type, Visibility};

pub(super) enum DeclItem {
    Type(Type),
    Floor(Type, LitStr),
}

impl Parse for DeclItem {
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
                return Err(args.error("expected nonnegative(Reduction, \"rule.name\")"));
            }
            Ok(Self::Floor(index, name))
        } else {
            input.parse().map(Self::Type)
        }
    }
}

pub(super) struct Program {
    pub(super) vis: Visibility,
    pub(super) ident: Ident,
    pub(super) name: Option<LitStr>,
    pub(super) version: Option<LitInt>,
    pub(super) imports: Vec<Type>,
    pub(super) declared: Vec<Type>,
    pub(super) resources: Vec<Type>,
    pub(super) floors: Vec<(Type, LitStr)>,
    pub(super) authorization: Option<Expr>,
    /// The program this one is the public face of.
    pub(super) face_of: Option<Type>,
    pub(super) exposures: Vec<super::expose::Exposure>,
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
            vis,
            ident,
            name: None,
            version: None,
            imports: Vec::new(),
            declared: Vec::new(),
            resources: Vec::new(),
            floors: Vec::new(),
            authorization: None,
            face_of: None,
            exposures: Vec::new(),
            span,
        };
        let mut seen_declare = std::collections::BTreeSet::new();
        let mut seen_imports = false;
        let mut seen_resources = false;
        let mut seen_types = std::collections::BTreeSet::new();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            if key == "expose" && kind == Kind::Whole {
                program
                    .exposures
                    .push(super::expose::Exposure::parse(input)?);
                if input.peek(Token![,]) {
                    input.parse::<Token![,]>()?;
                }
                continue;
            }
            input.parse::<Token![:]>()?;
            let repeated = || Error::new(key.span(), format!("`{key}` is given twice"));
            let name = key.to_string();
            let import_key = kind.imports();
            if kind == Kind::Part && name != "declare" && name != "resources" && name != import_key
            {
                return Err(Error::new(
                    key.span(),
                    format!("unknown key `{key}`; worth_part! accepts `uses: [...]`, `resources: [...]`, and `declare: [...]`"),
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
                "resources" => {
                    if seen_resources {
                        return Err(repeated());
                    }
                    seen_resources = true;
                    let content;
                    bracketed!(content in input);
                    let types: Vec<Type> =
                        Punctuated::<Type, Token![,]>::parse_terminated(&content)?
                            .into_iter()
                            .collect();
                    let mut seen_res = std::collections::BTreeSet::new();
                    for ty in &types {
                        if !seen_res.insert(quote!(#ty).to_string()) {
                            return Err(Error::new_spanned(
                                ty,
                                "duplicate entry in resources: remove this second entry",
                            ));
                        }
                    }
                    program.resources = types;
                }
                k if k == import_key => {
                    if seen_imports {
                        return Err(repeated());
                    }
                    seen_imports = true;
                    let content;
                    bracketed!(content in input);
                    let types: Vec<Type> =
                        Punctuated::<Type, Token![,]>::parse_terminated(&content)?
                            .into_iter()
                            .collect();
                    let mut seen_parts = std::collections::BTreeSet::new();
                    for ty in &types {
                        if !seen_parts.insert(quote!(#ty).to_string()) {
                            return Err(Error::new_spanned(
                                ty,
                                format!("duplicate entry in {key}: remove this second entry"),
                            ));
                        }
                    }
                    program.imports = types;
                }
                "declare" | "records" | "effects" | "actions" => {
                    if !seen_declare.insert(name.clone()) {
                        return Err(repeated());
                    }

                    let content;
                    bracketed!(content in input);
                    let items = Punctuated::<DeclItem, Token![,]>::parse_terminated(&content)?;
                    for item in items {
                        match item {
                            DeclItem::Type(ty) => {
                                if !seen_types.insert(quote!(#ty).to_string()) {
                                    return Err(Error::new_spanned(
                                        ty,
                                        "duplicate declaration in declare: remove this second entry",
                                    ));
                                }
                                program.declared.push(ty);
                            }
                            DeclItem::Floor(index, rule_name) => {
                                program.floors.push((index, rule_name));
                            }
                        }
                    }
                }
                _ => {
                    return Err(Error::new(
                        key.span(),
                        format!(
                            "unknown key `{key}`; worth_program! accepts `name`, `version`, `face_of`, `parts`, `resources`, `declare`, `authorization` (put all declared types in `declare: [...]`)"
                        ),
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

    /// A face repeats nothing the program behind it states for both.
    fn check_face(&self) -> Result<()> {
        let states_more = self.name.is_some()
            || self.version.is_some()
            || self.authorization.is_some()
            || !self.floors.is_empty()
            || !self.imports.is_empty();
        match &self.face_of {
            Some(whole) if states_more => Err(Error::new_spanned(
                whole,
                "a `face_of` program only lists types in `declare: [...]` that the program behind it declares; that program states everything else",
            )),
            _ => Ok(()),
        }
    }
}
