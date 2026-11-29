//! Scope declaration parsing for `#[derive(WorthQuery)]`.
use super::super::DERIVE;
use crate::grammar::{field_selector::FieldSelector, Once};
use proc_macro2::{Span, TokenStream};
use syn::{Ident, LitStr, Path, Type};

pub(in crate::query) enum StructScope {
    Resolved(QueryScope),
    FieldSelection {
        selection: FieldSelector,
        column: Option<LitStr>,
        span: Span,
    },
}

pub(in crate::query) enum QueryScope {
    Field {
        member: Ident,
        value_ty: Type,
        selection: Type,
        column: TokenStream,
    },
    Principal {
        selection: Type,
        column: TokenStream,
    },
    Value {
        selection: Type,
        column: TokenStream,
        function: Path,
    },
}

impl QueryScope {
    pub(in crate::query) fn selected_column(&self) -> (&Type, &TokenStream) {
        match self {
            Self::Field {
                selection, column, ..
            }
            | Self::Principal { selection, column }
            | Self::Value {
                selection, column, ..
            } => (selection, column),
        }
    }
}

pub(super) fn resolve_struct_scope(
    principal: Once<FieldSelector>,
    selection: Once<FieldSelector>,
    function: Once<Path>,
    column: Once<LitStr>,
) -> syn::Result<Option<StructScope>> {
    let value_span = selection.span().or(function.span());
    if let Some(span) = principal.span() {
        if let Some(conflict) = value_span {
            return Err(syn::Error::new(conflict, "a query has exactly one scope"));
        }
        let selection = principal.required(span, DERIVE)?;
        let (selection, column) = selection.resolve(column.optional(), span)?;
        return Ok(Some(StructScope::Resolved(QueryScope::Principal {
            selection,
            column,
        })));
    }
    let Some(span) = value_span else {
        if let Some(col_span) = column.span() {
            return Err(syn::Error::new(
                col_span,
                "`scope_column` requires struct-level `principal_scope` or `scope`",
            ));
        }
        return Ok(None);
    };
    let selection = selection.required(span, DERIVE)?;
    let column = column.optional();
    match function.optional() {
        Some(function) => {
            let (selection, column) = selection.resolve(column, span)?;
            Ok(Some(StructScope::Resolved(QueryScope::Value {
                selection,
                column,
                function,
            })))
        }
        None => Ok(Some(StructScope::FieldSelection {
            selection,
            column,
            span,
        })),
    }
}
