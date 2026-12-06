//! Compile-time write capabilities implied by the forwarded `access(writes: [..])`.
//!
//! A nominal record column (`Row::COL.field`) names its key through
//! `RecordColumnMember::WriteMarker`, so the field an action's installed access
//! may write is also the field its typed writes accept: `OperationWrites<Operation>`
//! holds for that key without a repeated `writes(..)` list. Other entries (selection calls, fragment includes) keep
//! their explicit capability declaration. A generic action keeps it too: its
//! marker projection would depend on the action's own parameters.
use crate::grammar::field_selector::FieldSelector;
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::{quote, ToTokens};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Expr, Ident, Token, Type};

mod relation;
pub(crate) use relation::lower_relation_writes;

pub(crate) fn lower_markers(access: TokenStream) -> syn::Result<TokenStream> {
    let (operation, access) = (|input: syn::parse::ParseStream<'_>| {
        Ok((input.parse::<Ident>()?, input.parse::<TokenStream>()?))
    })
    .parse2(access)?;
    let declaration = crate::facade_paths::declaration();
    let markers = with_declared_writes(Vec::new(), Some(&access), false, Vec::new())
        .into_iter()
        .flat_map(|(_, markers)| markers);
    Ok(quote!(#declaration::worth_query_operation_writes!(#operation => [#(#markers),*]);))
}

pub(crate) fn with_declared_writes(
    mut capabilities: Vec<(Ident, Vec<Type>)>,
    access: Option<&TokenStream>,
    generic: bool,
    relation_markers: Vec<Type>,
) -> Vec<(Ident, Vec<Type>)> {
    let position = capabilities.iter().position(|(kind, _)| kind == "writes");
    let mut seen = position.map_or_else(Vec::new, |index| {
        capabilities[index].1.iter().map(spelling).collect()
    });
    let markers: Vec<Type> = access
        .filter(|_| !generic)
        .into_iter()
        .flat_map(write_clauses)
        .flat_map(nominal_markers)
        .chain(relation_markers)
        .filter(|marker| {
            let marker = spelling(marker);
            let fresh = !seen.contains(&marker);
            seen.push(marker);
            fresh
        })
        .collect();
    match (position, markers.is_empty()) {
        (_, true) => {}
        (Some(index), false) => capabilities[index].1.extend(markers),
        (None, false) => capabilities.push((
            Ident::new("writes", proc_macro2::Span::call_site()),
            markers,
        )),
    }
    capabilities
}

/// The bracketed members of every top-level `writes: [..]` clause.
fn write_clauses(access: &TokenStream) -> Vec<TokenStream> {
    let tokens: Vec<TokenTree> = access.clone().into_iter().collect();
    tokens
        .windows(3)
        .filter_map(|clause| match clause {
            [TokenTree::Ident(kind), TokenTree::Punct(colon), TokenTree::Group(members)]
                if kind == "writes"
                    && colon.as_char() == ':'
                    && members.delimiter() == Delimiter::Bracket =>
            {
                Some(members.stream())
            }
            _ => None,
        })
        .collect()
}

fn nominal_markers(members: TokenStream) -> Vec<Type> {
    let Ok(members) = Punctuated::<Expr, Token![,]>::parse_terminated.parse2(members) else {
        return Vec::new();
    };
    members
        .into_iter()
        .filter_map(|member| match syn::parse2(member.into_token_stream()) {
            Ok(FieldSelector::Nominal { write_marker, .. }) => Some(write_marker),
            _ => None,
        })
        .collect()
}

fn spelling(marker: &Type) -> String {
    marker.to_token_stream().to_string()
}

#[cfg(test)]
mod tests {
    fn expanded(attributes: &str, generics: &str) -> String {
        let source = format!(
            "#[worth_query(schema = S, context = C, namespace = NS, input = I, operation = O, \
             binding = B, result = R, decision = D, scope = Key, scope_value = rules::key, \
             {attributes})] struct Relabel{generics} {{ bin: u64 }}"
        );
        let input = syn::parse_str(&source).expect("the court input parses");
        let expanded = crate::action::expand(&input).expect("the action is accepted");
        expanded.to_string().split_whitespace().collect()
    }

    fn marker() -> String {
        let fragment = "::worth_query_decl::facade::application_schema::fragment";
        format!(
            "<Factsas{fragment}::RecordColumnMember<{{{fragment}::column_member(\"label\")}}>>\
             ::WriteMarker"
        )
    }

    #[test]
    fn a_nominal_access_write_is_a_compile_time_write_capability_once() {
        let derived = expanded(
            "access(writes: [Facts::COL.label, Facts::COL.label, Facts::label()];)",
            "",
        );
        let marker = marker();
        assert_eq!(derived.matches(&marker).count(), 1, "{derived}");
        assert!(derived.contains(&format!(";writes[{marker}]")), "{derived}");
        let merged = expanded("writes(Title), access(writes: [Facts::COL.label];)", "");
        assert!(
            merged.contains(&format!(";writes[Title,{marker}]")),
            "{merged}"
        );
    }

    #[test]
    fn selection_calls_and_generic_actions_keep_their_explicit_capabilities() {
        let called = expanded("access(writes: [Facts::label()];)", "");
        assert!(!called.contains("WriteMarker"), "{called}");
        let generic = expanded("access(writes: [Facts::COL.label];)", "<T>");
        assert!(!generic.contains("WriteMarker"), "{generic}");
    }

    #[test]
    fn record_access_forwards_row_types_without_resolving_them_in_the_derive() {
        let derived = expanded(
            "access(init_records: [rows::Facts]; write_records: [rows::Facts];)",
            "",
        );
        assert!(derived.contains("init_records:[rows::Facts];"), "{derived}");
        assert!(
            derived.contains("write_records:[rows::Facts];"),
            "{derived}"
        );
        assert!(!derived.contains("WriteMarker"), "{derived}");
    }
}
