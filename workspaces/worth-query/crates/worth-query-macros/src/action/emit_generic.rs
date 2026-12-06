//! Generic action companions supply the same operation and mutation contracts.
use super::emit::identity;
use super::grammar::{ActionDeclaration, Scope};
use crate::facade_paths::declaration;
use crate::grammar::Header;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

pub(super) fn operation(
    header: &Header<'_>,
    spec: &ActionDeclaration,
    access: Option<TokenStream>,
) -> TokenStream {
    let decl = declaration();
    let model = quote!(#decl::application_schema);
    let (parameters, arguments, constraints) = header.split();
    let (operation, schema, input) = (&spec.operation, &spec.schema, &spec.input);
    let marker = header.companion(operation);
    let name = spec
        .identities
        .rename
        .as_ref()
        .map_or_else(|| quote!(stringify!(#operation)), |name| quote!(#name));
    let access = access.map(|access| {
        let (_, column) = spec.scope.selected_column();
        quote! {
            #decl::worth_query_operation!(@generic_action [#column]
                ([#parameters] [#constraints] [#operation #arguments]) [#schema] #access
            );
        }
    });
    let capabilities = spec.capabilities.iter().map(|(kind, members)| {
        let trait_name = format_ident!("Operation{}", crate::case::pascal_case(&kind.to_string()));
        quote! {
            #(impl #parameters #model::#trait_name<#operation #arguments> for #members #constraints {})*
        }
    });
    quote! {
        #marker
        impl #parameters #model::ApplicationOperationMarkerIdentity<#schema>
            for #operation #arguments #constraints
        {
            type InputBinding = #input #arguments;
            const IDENTIFIER: &'static str = #name;
        }
        impl #parameters #operation #arguments #constraints {
            pub const fn reference() -> #model::ApplicationOperationRef<
                #schema, Self, <#input #arguments as #model::ApplicationStructuredValueBinding>::Value,
            > {
                #model::ApplicationOperationRef::from_declaration()
            }
        }
        #access
        #(#capabilities)*
    }
}

pub(super) fn mutation_binding(header: &Header<'_>, spec: &ActionDeclaration) -> TokenStream {
    let ActionDeclaration {
        schema,
        context,
        input,
        operation,
        binding,
        result,
        decision,
        ..
    } = spec;
    let (request, vis) = (header.ident, header.visibility);
    let (parameters, arguments, constraints) = header.split();
    let decl = declaration();
    let model = quote!(#decl::application_schema);
    let mutation = quote!(#decl::application_operation);
    let context = quote!(<#context as #model::ApplicationBindingContext<#schema>>);
    let binding_identity = identity(spec, "binding");
    let handler_identity = identity(spec, if spec.body { "body" } else { "handler" });
    let program = spec.program.then(|| quote!(required));
    let (authority, requirements) = spec
        .workflow_requirements
        .as_ref()
        .map(|requirements| (quote!(required), quote!(#requirements)))
        .unzip();
    let inspection = &spec.inspection_disclosure;
    let coupled = spec
        .coupled_outputs
        .as_ref()
        .map(|body| quote!(coupled_outputs #body,));
    let source = spec.require_from_query.as_ref().map(|query| {
        quote!(source #decl::application_operation::ApplicationQueryMutationSource<#query>,)
    });
    let outputs = spec.outputs.as_ref().map_or_else(
        || quote!(#mutation::NoApplicationMutationOutputs),
        |outputs| quote!(#outputs),
    );
    let (selection, field) = spec.scope.selected_column();
    let (scope, scope_value) = match &spec.scope {
        Scope::Principal { .. } => (
            quote!(#mutation::ApplicationMutationPrincipalScope<#selection>),
            quote!(#mutation::ApplicationMutationPrincipalScope::new(#field)),
        ),
        scope => {
            let read = match scope {
                Scope::Value { function, .. } => quote!((#function)(self)),
                _ => quote!(Self::worth_query_scope(self)),
            };
            (
                quote!(#mutation::ApplicationMutationFieldScope<#selection>),
                quote!(#mutation::ApplicationMutationFieldScope::new(#field, #read)),
            )
        }
    };
    quote! {
        #decl::worth_query_mutation_binding!(@binding
            #vis #binding generics [#parameters] [#arguments] [#constraints]
            for #request #arguments, schema #schema,
            identity #binding_identity, input #input #arguments, operation #operation #arguments,
            result #result, idempotency #context::IdempotencyKey, identity #context::IDEMPOTENCY_IDENTITY,
            decision #decision, denial #context::DenialBinding, handler identity #handler_identity,
            program #program, workflow_authority #authority,
            workflow_requirements #requirements, inspection_disclosure #inspection,
            #coupled outputs #outputs, #source
            principal #context::PrincipalBinding, mapping #context::Mapping,
            principal_entity #context::Principal, principal_identity #context::PrincipalIdentity,
            identity_binding #context::PrincipalIdentityBinding,
            scope_binding #scope, scope_field_type #selection, scope_field #field,
            principal_reference #context::principal_binding(),
        );
        impl #parameters #mutation::ApplicationMutationIntent<#schema>
            for #request #arguments #constraints
        {
            type Binding = #binding #arguments;

            fn input(&self) -> &Self {
                self
            }

            fn scope_binding(&self) -> #scope {
                #scope_value
            }
        }
    }
}
