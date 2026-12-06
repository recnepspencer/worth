//! WorthQueryReading lowers to its existing declaration contract.
use crate::facade_paths::host;
use crate::grammar::field_selector::FieldSelector;
use crate::grammar::{unknown_key, value, visit_keys, Header, Once};
use crate::read_operation;
use memoize::Memoize;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use reads::Reads;
use syn::{DeriveInput, Expr, LitInt, Type};

mod memoize;
mod reads;
#[cfg(test)]
mod tests;

const DERIVE: &str = "WorthQueryReading";
const KEYS: &[&str] = &[
    "schema",
    "identity",
    "scope",
    "operation",
    "version",
    "parameters",
    "reads",
    "stopped",
    "root",
    "context",
    "memoize",
];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut identity = Once::<Expr>::new("identity");
    let mut scope = Once::<Type>::new("scope");
    let mut operation = Once::<Type>::new("operation");
    let mut version = Once::<LitInt>::new("version");
    let mut reading_parameters = Once::<Type>::new("parameters");
    let mut reads = Once::<Reads>::new("reads");
    let mut stopped = Once::<Type>::new("stopped");
    let mut root = Once::<FieldSelector>::new("root");
    let mut context = Once::<Type>::new("context");
    let mut memoize = Once::<Memoize>::new("memoize");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "identity" => identity.set(meta, value(meta)?),
        "scope" => scope.set(meta, value(meta)?),
        "operation" => operation.set(meta, value(meta)?),
        "version" => version.set(meta, value(meta)?),
        "parameters" => reading_parameters.set(meta, value(meta)?),
        "reads" => reads.set(meta, Reads::parse_group(meta)?),
        "stopped" => stopped.set(meta, value(meta)?),
        "root" => root.set(meta, value(meta)?),
        "context" => context.set(meta, value(meta)?),
        "memoize" => memoize.set(meta, Memoize::parse(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let header = Header::new(input);
    let name = header.ident;
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let schema = schema.required(span, DERIVE)?;
    let identity = identity.required(span, DERIVE)?;
    let scope = scope.required(span, DERIVE)?;
    reads.refuse_unless(
        !operation.is_set(),
        "a reading with an existing read operation",
    )?;
    let session = match (root.span(), context.span()) {
        (Some(_), Some(_)) => Some((
            root.required(span, DERIVE)?.resolve(None, span)?,
            context.required(span, DERIVE)?,
        )),
        (None, None) => None,
        (Some(at), None) | (None, Some(at)) => {
            return Err(syn::Error::new(
                at,
                "a session reading names both `root = Row::COL.field` and `context = ..`",
            ))
        }
    };
    let memo_span = memoize.span();
    let memoize = memoize.optional();
    let (operation, marker) = if let Some(operation) = operation.optional() {
        (quote!(#operation), TokenStream::new())
    } else {
        let operation = format_ident!("{name}Read");
        let reads = reads.optional().unwrap_or_default();
        if !reads.abilities().is_empty()
            && let (Some(memo), Some(at)) = (&memoize, memo_span)
        {
            memo.require_principal_scope(at)?;
        }
        let access = reads.access(&scope);
        let marker = read_operation::emit_authorized(
            &header,
            &operation,
            &schema,
            &access,
            reads.abilities(),
            reads.scope_registration(&schema, &scope),
        );
        (quote!(#operation #arguments), marker)
    };
    let version = version.optional().unwrap_or_else(|| syn::parse_quote!(1));
    let reading_parameters = reading_parameters
        .optional()
        .unwrap_or_else(|| syn::parse_quote!(()));
    let stopped = stopped
        .optional()
        .unwrap_or_else(|| syn::parse_quote!(::core::convert::Infallible));
    let host = host();
    let memo = memoize.map(|memoize| memoize.contract(&schema));
    let session = session.map(|((selection, value), context)| {
        quote! {
            impl #parameters #host::primary_graph::WorthQuerySessionReading<#schema>
                for #name #arguments #constraints
            {
                type Context = #context;
                type Root = #selection;

                fn root() -> Self::Root {
                    #value
                }
            }
        }
    });
    Ok(quote! {
        #marker
        impl #parameters #host::primary_graph::WorthQueryReadingMeta<#schema>
            for #name #arguments #constraints
        {
            const IDENTITY: &'static str = #identity;
            const VERSION: u32 = #version;
            #memo
            type Operation = #operation;
            type Scope = #scope;
            type Parameters = #reading_parameters;
            type Stopped = #stopped;
        }
        #session
    })
}
