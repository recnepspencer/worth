//! Typed relation write entries name both the capability marker and selection.

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::quote;
use syn::{
    parse::{Parse, ParseStream, Parser},
    punctuated::Punctuated,
    Expr, Token, Type,
};

pub(crate) fn lower_relation_writes(
    access: Option<TokenStream>,
) -> syn::Result<(Option<TokenStream>, Vec<Type>)> {
    let Some(access) = access else {
        return Ok((None, Vec::new()));
    };
    let tokens: Vec<_> = access.into_iter().collect();
    let mut lowered = TokenStream::new();
    let mut markers = Vec::new();
    let mut position = 0;
    while position < tokens.len() {
        if let [TokenTree::Ident(kind), TokenTree::Punct(colon), TokenTree::Group(group), TokenTree::Punct(end), ..] =
            &tokens[position..]
            && kind == "writes"
            && colon.as_char() == ':'
            && group.delimiter() == Delimiter::Bracket
            && end.as_char() == ';'
            && has_fat_arrow(group.stream())
        {
            let (fields, relations) = lower_members(group.stream(), &mut markers)?;
            lowered.extend(quote!(writes: [#fields]; writes_relation_fields: [#relations];));
            position += 4;
        } else {
            lowered.extend([tokens[position].clone()]);
            position += 1;
        }
    }
    Ok((Some(lowered), markers))
}

fn has_fat_arrow(members: TokenStream) -> bool {
    let mut tokens = members.into_iter().peekable();
    while let Some(token) = tokens.next() {
        if matches!(token, TokenTree::Punct(punct) if punct.as_char() == '=')
            && matches!(tokens.peek(), Some(TokenTree::Punct(punct)) if punct.as_char() == '>')
        {
            return true;
        }
    }
    false
}

fn lower_members(
    members: TokenStream,
    markers: &mut Vec<Type>,
) -> syn::Result<(TokenStream, TokenStream)> {
    let members = Punctuated::<WriteMember, Token![,]>::parse_terminated.parse2(members)?;
    let mut fields = TokenStream::new();
    let mut relations = TokenStream::new();
    for member in members {
        match member {
            WriteMember::Field(selection) => fields.extend(quote!(#selection,)),
            WriteMember::Relation(marker, selection) => {
                relations.extend(quote!(#marker => #selection,));
                markers.push(marker);
            }
        }
    }
    Ok((fields, relations))
}

enum WriteMember {
    Field(Expr),
    Relation(Type, Expr),
}

impl Parse for WriteMember {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let typed = input.fork();
        if typed.parse::<Type>().is_ok() && typed.peek(Token![=>]) {
            let marker = input.parse()?;
            input.parse::<Token![=>]>()?;
            Ok(Self::Relation(marker, input.parse()?))
        } else {
            Ok(Self::Field(input.parse()?))
        }
    }
}
