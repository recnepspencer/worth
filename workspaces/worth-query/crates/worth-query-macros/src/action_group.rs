//! Shared action coordinates. The action derive resolves them after Rust
//! processes conditional attributes on each declaration and its fields.
use crate::grammar::field_selector::FieldSelector;
use crate::grammar::{flag, value, Once};
use crate::identity_member::RawMember;
use proc_macro2::{TokenStream, TokenTree};
use quote::quote;
use syn::parse::{Parse, ParseStream, Parser};
use syn::{parse_quote_spanned, Attribute, Data, DeriveInput, Expr, Path, Token, Type};

#[cfg(test)]
mod tests;

pub(crate) struct ActionGroup {
    defaults: TokenStream,
    actions: Vec<DeriveInput>,
}

impl Parse for ActionGroup {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut defaults = TokenStream::new();
        while !input.peek(Token![;]) {
            if input.is_empty() {
                return Err(input.error("expected `;` after worth_query_actions! defaults"));
            }
            defaults.extend([input.parse::<TokenTree>()?]);
        }
        let separator: Token![;] = input.parse()?;
        if defaults.is_empty() {
            return Err(syn::Error::new(
                separator.span,
                "expected action group defaults",
            ));
        }
        ActionDefaults::parse(defaults.clone())?;

        let mut actions = Vec::new();
        while !input.is_empty() {
            let action: DeriveInput = input.parse()?;
            if !matches!(action.data, Data::Struct(_)) {
                return Err(syn::Error::new(
                    action.ident.span(),
                    "expected an action struct",
                ));
            }
            actions.push(action);
        }
        if actions.is_empty() {
            return Err(input.error("expected at least one action struct"));
        }
        Ok(Self { defaults, actions })
    }
}

impl ActionGroup {
    pub(crate) fn expand(self) -> TokenStream {
        let defaults = self.defaults;
        let actions = self.actions.into_iter().map(|mut action| {
            action.attrs.push(parse_quote_spanned!(action.ident.span()=>
                #[worth_query_action_defaults(#defaults)]
            ));
            action
        });
        quote!(#(#actions)*)
    }
}

pub(crate) struct ActionDefaults {
    pub(crate) schema: Once<Type>,
    pub(crate) context: Once<Type>,
    pub(crate) namespace: Once<Path>,
    pub(crate) member: Once<RawMember>,
    pub(crate) program: Once<bool>,
    pub(crate) scope: FixedScopeDefaults,
}

pub(crate) struct FixedScopeDefaults {
    pub(crate) selection: Once<FieldSelector>,
    pub(crate) constant: Once<Expr>,
}

impl ActionDefaults {
    pub(crate) fn from_attributes(attrs: &[Attribute]) -> syn::Result<Option<Self>> {
        let mut defaults = None;
        for attr in attrs
            .iter()
            .filter(|attr| attr.path().is_ident("worth_query_action_defaults"))
        {
            if defaults.is_some() {
                return Err(syn::Error::new_spanned(
                    attr,
                    "an action can belong to only one group",
                ));
            }
            defaults = Some(Self::parse(attr.parse_args()?)?);
        }
        Ok(defaults)
    }

    fn parse(tokens: TokenStream) -> syn::Result<Self> {
        let mut defaults = Self {
            schema: Once::new("schema"),
            context: Once::new("context"),
            namespace: Once::new("namespace"),
            member: Once::new("member"),
            program: Once::new("program"),
            scope: FixedScopeDefaults {
                selection: Once::new("scope"),
                constant: Once::new("scope_const"),
            },
        };
        syn::meta::parser(|meta| {
            let key = meta.path.get_ident().map(ToString::to_string);
            match key.as_deref() {
                Some("schema") => defaults.schema.set(&meta, value(&meta)?),
                Some("context") => defaults.context.set(&meta, value(&meta)?),
                Some("namespace") => defaults.namespace.set(&meta, value(&meta)?),
                Some("member") => {
                    flag(&meta)?;
                    defaults.member.set(&meta, None)
                }
                Some("program") => defaults.program.set(&meta, flag(&meta)?),
                Some("scope") => defaults.scope.selection.set(&meta, value(&meta)?),
                Some("scope_const") => defaults.scope.constant.set(&meta, value(&meta)?),
                _ => Err(meta.error(
                    "expected an action group default: schema, context, namespace, scope, scope_const, member or program",
                )),
            }
        })
        .parse2(tokens)?;
        Ok(defaults)
    }
}
