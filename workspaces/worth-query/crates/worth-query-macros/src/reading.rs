//! WorthQueryReading lowers to its existing declaration contract.
use crate::facade_paths::{declaration, host};
use crate::grammar::{type_list, unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{DeriveInput, LitInt, LitStr, Type};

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
];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut identity = Once::<LitStr>::new("identity");
    let mut scope = Once::<Type>::new("scope");
    let mut operation = Once::<Type>::new("operation");
    let mut version = Once::<LitInt>::new("version");
    let mut reading_parameters = Once::<Type>::new("parameters");
    let mut reads = Once::<Vec<Type>>::new("reads");
    let mut stopped = Once::<Type>::new("stopped");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "identity" => identity.set(meta, value(meta)?),
        "scope" => scope.set(meta, value(meta)?),
        "operation" => operation.set(meta, value(meta)?),
        "version" => version.set(meta, value(meta)?),
        "parameters" => reading_parameters.set(meta, value(meta)?),
        "reads" => reads.set(meta, type_list(meta)?),
        "stopped" => stopped.set(meta, value(meta)?),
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
    let decl = declaration();
    let model = quote!(#decl::application_schema);
    let (operation, marker) = if let Some(operation) = operation.optional() {
        (quote!(#operation), TokenStream::new())
    } else {
        let operation = format_ident!("{name}Read");
        let marker = header.companion(&operation);
        let reads = reads.optional().unwrap_or_default();
        (
            quote!(#operation #arguments),
            quote! {
                #marker
                impl #parameters #model::ApplicationOperationMarkerIdentity<#schema>
                    for #operation #arguments #constraints
                {
                    type InputBinding = #model::UnitApplicationValueBinding;
                    const IDENTIFIER: &'static str = stringify!(#operation);
                }
                impl #parameters #operation #arguments #constraints {
                    pub const fn reference() -> #model::ApplicationOperationRef<#schema, Self, ()> {
                        #model::ApplicationOperationRef::from_declaration()
                    }
                }
                #decl::worth_query_operation!(@generic_action
                    ([#parameters] [#constraints] [#operation #arguments]) [#schema];
                    access { read_entities: [#(#reads),*]; }
                );
                impl #parameters #model::fragment::Registration<#schema>
                    for #operation #arguments #constraints
                {
                    fn register(
                        schema: #model::ApplicationSchemaDeclarationBuilder<#schema>,
                    ) -> ::core::result::Result<
                        #model::ApplicationSchemaDeclarationBuilder<#schema>,
                        #model::ApplicationSchemaDeclarationDenial,
                    > {
                        Ok(schema.declared_operation(
                            Self::reference().definition().no_external_effect().no_aftermath().finish(),
                        ))
                    }
                }
            },
        )
    };
    let version = version.optional().unwrap_or_else(|| syn::parse_quote!(1));
    let reading_parameters = reading_parameters
        .optional()
        .unwrap_or_else(|| syn::parse_quote!(()));
    let stopped = stopped
        .optional()
        .unwrap_or_else(|| syn::parse_quote!(::core::convert::Infallible));
    let host = host();
    Ok(quote! {
        #marker
        impl #parameters #host::primary_graph::WorthQueryReadingMeta<#schema>
            for #name #arguments #constraints
        {
            const IDENTITY: &'static str = #identity;
            const VERSION: u32 = #version;
            type Operation = #operation;
            type Scope = #scope;
            type Parameters = #reading_parameters;
            type Stopped = #stopped;
        }
    })
}
