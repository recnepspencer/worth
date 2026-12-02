//! A legacy selection type or a record's nominal column constant.
use super::selection_column;
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::{Expr, ExprField, Ident, LitStr, Member, Token, Type};

pub(crate) enum FieldSelector {
    Selection(Type),
    Nominal {
        selection: Type,
        /// The column key its operations' write capability names.
        write_marker: Type,
        value: ExprField,
    },
}

impl Parse for FieldSelector {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let fork = input.fork();
        if let Ok(ty) = fork.parse::<Type>()
            && !fork.peek(Token![.])
        {
            input.parse::<Type>()?;
            return Ok(Self::Selection(ty));
        }
        let expression: Expr = input.parse()?;
        let Expr::Field(value) = expression else {
            return Err(syn::Error::new_spanned(
                expression,
                "expected a record column such as Row::COL.field",
            ));
        };
        let Expr::Path(row_columns) = value.base.as_ref() else {
            return Err(nominal_error(&value));
        };
        let Member::Named(field) = &value.member else {
            return Err(nominal_error(&value));
        };
        let mut path = row_columns.path.clone();
        let last = path.segments.pop().ok_or_else(|| nominal_error(&value))?;
        if row_columns.qself.is_some() || last.value().ident != "COL" {
            return Err(nominal_error(&value));
        }
        path.segments.pop_punct();
        if path.segments.is_empty() {
            return Err(nominal_error(&value));
        }
        let frag = crate::facade_paths::fragment();
        let member = column_member(field);
        let selection = syn::parse_quote!(<#path as #frag::RecordColumnMember<#member>>::Selector);
        let write_marker =
            syn::parse_quote!(<#path as #frag::RecordColumnMember<#member>>::WriteMarker);
        Ok(Self::Nominal {
            selection,
            write_marker,
            value,
        })
    }
}

impl FieldSelector {
    pub(crate) fn resolve(
        self,
        column: Option<LitStr>,
        span: Span,
    ) -> syn::Result<(Type, TokenStream)> {
        match self {
            Self::Selection(selection) => {
                let column = selection_column(&selection, column, span)?;
                let value = quote!(<#selection>::at(#column));
                Ok((selection, value))
            }
            Self::Nominal { .. } if column.is_some() => Err(syn::Error::new_spanned(
                column,
                "a nominal column already identifies its stored path",
            )),
            Self::Nominal {
                selection, value, ..
            } => Ok((selection, quote!(#value))),
        }
    }
}

pub(crate) fn column_key(row: &Ident, field: &Ident) -> Ident {
    format_ident!("__Worth{}Column_{}", row, super::member_name(field))
}

pub(crate) fn column_member(field: &Ident) -> TokenStream {
    let frag = crate::facade_paths::fragment();
    let name = super::member_name(field);
    quote!({ #frag::column_member(#name) })
}

fn nominal_error(value: &ExprField) -> syn::Error {
    syn::Error::new_spanned(value, "expected a record column such as Row::COL.field")
}
