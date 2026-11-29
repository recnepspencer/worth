//! Request binding lowering owns authentication context and parameter preparation.
use super::emit::identity;
use super::grammar::{QueryDeclaration, QueryScope};
use crate::facade_paths::declaration;
use crate::grammar::Header;
use proc_macro2::TokenStream;
use quote::quote;
use syn::DeriveInput;

pub(super) fn binding(input: &DeriveInput, decl_spec: &QueryDeclaration) -> TokenStream {
    let header = Header::new(input);
    if !header.generics.params.is_empty() {
        return generic_binding(&header, decl_spec);
    }
    let (decl, request, vis) = (declaration(), &input.ident, &input.vis);
    let QueryDeclaration {
        schema,
        context,
        query,
        input: input_binding,
        binding,
        limits,
        ..
    } = decl_spec;
    let binding_identity = identity(decl_spec, "binding");
    let parameters_clause = if let Some(custom_fn) = &decl_spec.parameters_fn {
        quote!(parameters => #custom_fn,)
    } else if !decl_spec.params.is_empty() {
        quote!(try_parameters => #request::worth_query_try_parameters,)
    } else {
        TokenStream::new()
    };
    let scope = match &decl_spec.scope {
        QueryScope::Field {
            selection, column, ..
        } => quote! {
            scope #selection, field <#selection>::at(#column), value #request::worth_query_scope,
        },
        QueryScope::Principal { selection, column } => quote! {
            scope #selection, principal_field <#selection>::at(#column),
        },
        QueryScope::Value {
            selection,
            column,
            function,
        } => quote! {
            scope #selection, field <#selection>::at(#column), value #function,
        },
    };
    quote! {
        #decl::worth_query_query_binding!(
            #vis #binding for #request, schema #schema, context #context,
            identity #binding_identity, input #input_binding, query #query,
            #parameters_clause
            #scope
            limits results #limits
        );
    }
}

fn generic_binding(header: &Header<'_>, spec: &QueryDeclaration) -> TokenStream {
    let QueryDeclaration {
        schema,
        context,
        query,
        input,
        binding,
        limits,
        ..
    } = spec;
    let request = header.ident;
    let (parameters, arguments, constraints) = header.split();
    let decl = declaration();
    let (aq, model) = (
        quote!(#decl::application_query),
        quote!(#decl::application_schema),
    );
    let marker = header.companion(binding);
    let binding_type = quote!(#binding #arguments);
    let query_type = quote!(#query #arguments);
    let query_marker = quote!(<#query_type as #aq::ApplicationQueryMarkerIdentity<#schema>>);
    let context = quote!(<#context as #model::ApplicationBindingContext<#schema>>);
    let identity = identity(spec, "binding");
    let (selection, column) = spec.scope.selected_column();
    let field = quote!(<#selection>::at(#column));
    let (scope, build_scope) = match &spec.scope {
        QueryScope::Principal { .. } => (
            quote!(#aq::ApplicationQueryPrincipalScope<#selection>),
            quote!(#aq::ApplicationQueryPrincipalScope::new(#field)),
        ),
        QueryScope::Field { .. } => (
            quote!(#aq::ApplicationQueryFieldScope<#selection>),
            quote!(#aq::ApplicationQueryFieldScope::new(#field, Self::worth_query_scope(self))),
        ),
        QueryScope::Value { function, .. } => (
            quote!(#aq::ApplicationQueryFieldScope<#selection>),
            quote!(#aq::ApplicationQueryFieldScope::new(#field, (#function)(self))),
        ),
    };
    let parameter_methods = generic_parameter_methods(spec, &aq, &model, &query_type);
    quote! {
        #marker
        impl #parameters #aq::ApplicationQueryBinding<#schema> for #binding_type #constraints {
            type Input = #request #arguments;
            type InputBinding = #input #arguments;
            type Query = #query_type;
            type ParameterBinding = #query_marker::ParameterBinding;
            type ResultBinding = #query_marker::ResultBinding;
            type ScopeBinding = #scope;
            type PrincipalBinding = #context::PrincipalBinding;
            type Mapping = #context::Mapping;
            type Principal = #context::Principal;
            type PrincipalIdentity = #context::PrincipalIdentity;
            type PrincipalIdentityBinding = #context::PrincipalIdentityBinding;

            const IDENTITY: &'static str = #identity;
            const LIMITS: #aq::ApplicationQueryBindingLimits = #aq::ApplicationQueryBindingLimits::results(#limits);

            fn scope_field() -> #selection {
                #field
            }

            fn principal_binding() -> #model::ApplicationPrincipalBindingRef<
                #schema, Self::PrincipalBinding, Self::Mapping, Self::Principal,
                Self::PrincipalIdentity, Self::PrincipalIdentityBinding,
            > {
                #context::principal_binding()
            }
        }
        impl #parameters #aq::ApplicationQueryIntent<#schema> for #request #arguments #constraints {
            type Binding = #binding_type;

            #parameter_methods

            fn into_scope(self) -> #scope {
                #build_scope
            }
        }
    }
}

fn generic_parameter_methods(
    spec: &QueryDeclaration,
    query: &TokenStream,
    model: &TokenStream,
    marker: &TokenStream,
) -> TokenStream {
    let parameters = quote!(#query::ApplicationQueryParameters<#marker>);
    let (value, prepare) = match (&spec.parameters_fn, spec.params.is_empty()) {
        (Some(custom), _) => (quote!((#custom)(self)), None),
        (_, true) => (quote!(#query::ApplicationQueryParameters::new()), None),
        (_, false) => {
            let schema = &spec.schema;
            (
                quote!(Self::worth_query_try_parameters(self)
                    .expect("query parameters failed to encode; use prepare_parameters")),
                Some(quote! {
                    fn prepare_parameters(&self) -> ::core::result::Result<
                        #parameters, #query::ApplicationQueryInputPreparationDenial,
                    > {
                        <<Self::Binding as #query::ApplicationQueryBinding<#schema>>::InputBinding
                            as #model::ApplicationStructuredValueBinding>::validate(self)?;
                        Self::worth_query_try_parameters(self).map_err(
                            #query::ApplicationQueryInputPreparationDenial::ParameterEncoding,
                        )
                    }
                }),
            )
        }
    };
    quote! {
        fn parameters(&self) -> #parameters {
            #value
        }
        #prepare
    }
}
