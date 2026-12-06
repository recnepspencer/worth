//! An action lowers to the declaration macros a hand-written action invokes.
use super::grammar::{ActionDeclaration, Scope};
use crate::facade_paths::{declaration, fragment};
use crate::grammar::Header;
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{DeriveInput, Ident};

pub(super) fn action(input: &DeriveInput, action: &ActionDeclaration) -> TokenStream {
    let header = Header::new(input);
    let (decl, intent, vis) = (declaration(), header.ident, header.visibility);
    let input_binding = &action.input;
    let input_identity = identity(action, "input");
    let operation = operation(input, action);
    let binding = mutation_binding(input, action);
    let scope_value = scope_value(input, action);
    let input_fields = input_fields(input, action);
    let delivery = delivery(input, action);
    // An authored body reads input members; other handlers keep the default.
    let capture = action.body.then(|| quote!(, capture_input: true));
    let validate = action
        .validate
        .as_ref()
        .map(|validate| quote!(, validate: #validate));
    let declared_fields = (!action.input_fields.is_empty()).then(|| {
        let entries = action.input_fields.iter().map(|field| {
            let member = &field.member;
            let wire = &field.wire_name;
            let value_ty = &field.value_ty;
            let kind = if field.optional {
                quote!(optional)
            } else {
                quote!(required)
            };
            quote_spanned!(value_ty.span()=> #kind(#wire, #member: #value_ty))
        });
        quote!(, fields: [#(#entries),*])
    });
    let (parameters, arguments, constraints) = header.split();
    let input_contract = if header.generics.params.is_empty() {
        quote!(#decl::worth_query_structured_value_binding!(#vis #input_binding for #intent {
            identity: #input_identity #capture #validate #declared_fields
        });)
    } else {
        let marker = header.companion(input_binding);
        quote! {
            #marker
            #decl::worth_query_structured_value_binding!(@impl [#parameters] [#constraints]
                [#input_binding #arguments] for #intent #arguments {
                    identity: #input_identity #capture #validate #declared_fields
                }
            );
        }
    };
    quote! {
        #input_contract
        #operation
        #binding
        #scope_value
        #input_fields
        #delivery
    }
}

/// The namespace's identity for `role`, evaluated at compile time.
pub(super) fn identity(action: &ActionDeclaration, role: &str) -> TokenStream {
    let (decl, namespace) = (declaration(), &action.namespace);
    let role = Ident::new(role, Span::call_site());
    if action.identities.legacy.is_empty() {
        return quote!(#decl::worth_query_identity!(#namespace, #role));
    }
    let overrides = action.identities.legacy.iter().map(|(role, identity)| {
        let variant = Ident::new(&crate::case::pascal_case(role), identity.span());
        quote! {
            let namespace = match namespace.with_override(
                #decl::application_identity::ApplicationIdentityRole::#variant, #identity,
            ) {
                ::core::result::Result::Ok(namespace) => namespace,
                ::core::result::Result::Err(denial) => ::core::panic!("{}", denial.message()),
            };
        }
    });
    quote! {
        #decl::worth_query_identity!({
            let namespace = #namespace;
            #(#overrides)*
            namespace
        }, #role)
    }
}

/// `worth_query_operation!` with the forwarded access block and capabilities.
fn operation(input: &DeriveInput, action: &ActionDeclaration) -> TokenStream {
    let decl = declaration();
    let header = Header::new(input);
    let (vis, operation, schema, input_binding) =
        (&input.vis, &action.operation, &action.schema, &action.input);
    let rename = action
        .identities
        .rename
        .as_ref()
        .map(|name| quote!(, name #name));
    let access = action.access.clone().or_else(|| {
        action.body.then(|| {
            let (_, column) = action.scope.selected_column();
            quote!(read_fields: [#column];)
        })
    });
    let abilities = &action.abilities;
    let authorization = if action.principal_only {
        Some(quote!(principal_only: [];))
    } else {
        (!abilities.is_empty()).then(|| quote!(requires_abilities: [#(#abilities),*];))
    };
    let access = (access.is_some() || authorization.is_some())
        .then(|| quote!(; access { #access #authorization }));
    let authorization = authorization_mode(&header, action);
    if !header.generics.params.is_empty() {
        let operation = super::emit_generic::operation(&header, action, access);
        return quote!(#operation #authorization);
    }
    let capabilities = action
        .capabilities
        .iter()
        .map(|(kind, members)| quote!(; #kind [#(#members),*]));
    let scoped_action = access.as_ref().map(|_| {
        let (_, column) = action.scope.selected_column();
        quote!(@scoped_action [#column])
    });
    quote! {
        #decl::worth_query_operation!(
            #scoped_action #vis #operation for #schema, input #input_binding #rename #access #(#capabilities)*
        );
        #authorization
    }
}

fn authorization_mode(header: &Header<'_>, action: &ActionDeclaration) -> TokenStream {
    let (parameters, arguments, constraints) = header.split();
    let ActionDeclaration {
        schema,
        operation,
        abilities,
        ..
    } = action;
    let decl = declaration();
    let model = quote!(#decl::application_schema);
    let mode = if action.principal_only {
        quote!(#model::PrincipalOnly)
    } else if abilities.is_empty() {
        return TokenStream::new();
    } else {
        quote!(#model::RequiresAbilities<(#(#abilities,)*)>)
    };
    quote! {
        impl #parameters #model::ApplicationOperationAuthorization<#schema>
            for #operation #arguments #constraints
        {
            type Mode = #mode;
        }
    }
}

/// The contextual `worth_query_mutation_binding!`.
fn mutation_binding(input: &DeriveInput, action: &ActionDeclaration) -> TokenStream {
    let header = Header::new(input);
    if !header.generics.params.is_empty() {
        return super::emit_generic::mutation_binding(&header, action);
    }
    let decl = declaration();
    let (vis, intent) = (&input.vis, &input.ident);
    let ActionDeclaration {
        schema,
        context,
        input: input_binding,
        operation,
        binding,
        result,
        decision,
        ..
    } = action;
    let binding_identity = identity(action, "binding");
    let handler_identity = identity(action, if action.body { "body" } else { "handler" });
    let program = action.program.then(|| quote!(program required,));
    let workflow = action.workflow_requirements.as_ref().map(
        |requirements| quote!(workflow_authority required, workflow_requirements #requirements,),
    );
    let coupled = action
        .coupled_outputs
        .as_ref()
        .map(|body| quote!(coupled_outputs #body,));
    let inspection = action
        .inspection_disclosure
        .as_ref()
        .map(|disclosure| quote!(inspection_disclosure #disclosure,));
    let source = action.require_from_query.as_ref().map(|query| {
        quote!(source #decl::application_operation::ApplicationQueryMutationSource<#query>,)
    });
    let outputs = action.outputs.as_ref().map_or_else(
        || quote!(#decl::application_operation::NoApplicationMutationOutputs),
        |outputs| quote!(#outputs),
    );
    let scope = match &action.scope {
        Scope::Field {
            selection, column, ..
        } => quote! {
            scope #selection, field #column, value #intent::worth_query_scope,
        },
        Scope::Principal { selection, column } => quote! {
            scope #selection, principal_field #column,
        },
        Scope::Value {
            selection,
            column,
            function,
        } => quote! {
            scope #selection, field #column, value #function,
        },
        Scope::Const {
            selection, column, ..
        } => quote! {
            scope #selection, field #column, value #intent::worth_query_scope,
        },
    };
    quote! {
        #decl::worth_query_mutation_binding!(
            #vis #binding for #intent, schema #schema, context #context,
            identity #binding_identity, input #input_binding, operation #operation,
            result #result, decision #decision, handler identity #handler_identity,
            #program #workflow #inspection #coupled outputs #outputs, #source #scope
        );
    }
}

/// The scope value for the binding's field scope: the marked field's value or
/// the declared constant. A value whose type differs from the selection's
/// fails to compile at that field's type or constant expression.
fn scope_value(input: &DeriveInput, action: &ActionDeclaration) -> Option<TokenStream> {
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (frag, intent) = (fragment(), header.ident);
    let (member, value, selection) = match &action.scope {
        Scope::Field {
            member,
            value,
            selection,
            ..
        } => (member, value, selection),
        Scope::Const {
            selection, value, ..
        } => {
            return Some(quote! {
                impl #parameters #intent #arguments #constraints {
                    #[doc(hidden)]
                    fn worth_query_scope(_: &Self) -> <#selection as #frag::RecordSelection>::Value {
                        #value
                    }
                }
            });
        }
        Scope::Principal { .. } | Scope::Value { .. } => return None,
    };
    let read = quote_spanned!(value.span()=> ::core::clone::Clone::clone(&input.#member));
    // The read is spanned to the field so a non-`Clone` type is refused there;
    // a `Copy` field must not then report `clone_on_copy` in the application.
    Some(quote! {
        #[allow(clippy::clone_on_copy)]
        impl #parameters #intent #arguments #constraints {
            #[doc(hidden)]
            fn worth_query_scope(input: &Self) -> <#selection as #frag::RecordSelection>::Value {
                #read
            }
        }
    })
}

/// Emits nominal `<field>_input()` selectors with the declared wire name.
/// Body authoring checks them against the binding's field inventory. Each
/// accessor inherits its field's visibility, including private field types.
fn input_fields(input: &DeriveInput, action: &ActionDeclaration) -> Option<TokenStream> {
    if action.input_fields.is_empty() {
        return None;
    }
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (decl, intent, binding) = (declaration(), header.ident, &action.input);
    let input_binding = quote!(#binding #arguments);
    let aschema = quote!(#decl::application_schema);
    let accessors = action.input_fields.iter().map(|field| {
        let field_vis = &field.vis;
        let accessor = format_ident!("{}_input", field.member.unraw());
        let wire = &field.wire_name;
        let value_ty = &field.value_ty;
        let member = &field.member;
        let (presence, constructor) = if field.optional {
            (quote!(true), quote!(optional))
        } else {
            (quote!(false), quote!(required))
        };
        quote_spanned! {value_ty.span()=>
            #[allow(dead_code, non_snake_case)]
            #field_vis fn #accessor() -> #aschema::InputMember<#input_binding, #value_ty, #presence> {
                #aschema::InputMember::#constructor(#wire, |input: &Self| &input.#member)
            }
        }
    });
    Some(quote! {
        impl #parameters #intent #arguments #constraints {
            #(#accessors)*
        }
    })
}

fn delivery(input: &DeriveInput, action: &ActionDeclaration) -> TokenStream {
    let decl = declaration();
    let delivery = &action.delivery;
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let marker = header.companion(delivery);
    let (schema, binding) = (&action.schema, &action.binding);
    let completion = identity(action, "completion");
    let program = quote!(#decl::application_program);
    let mode = action.delivery_mode.as_ref().map_or_else(
        || quote!(#program::ApplicationSourceCompletion),
        |mode| quote!(#mode),
    );
    let composition = action.composition.as_ref().map(|(instance, feature)| {
        let intent = header.ident;
        let vis = header.visibility;
        quote! {
            impl #parameters #intent #arguments #constraints {
                /// Selects the declared action occurrence in its installed composition.
                #vis fn action_selector() -> #program::ApplicationActionSelector {
                    <#program::ApplicationActionReference<#schema, #instance, #feature, #binding #arguments, #delivery #arguments>
                        as #program::ApplicationAction<#schema, #binding #arguments>>::selector()
                }
            }
        }
    });
    quote! {
        #marker
        impl #parameters #decl::application_program::ApplicationActionDelivery<#schema, #binding #arguments>
            for #delivery #arguments #constraints
        {
            type Mode = #mode;
            const IDENTITY: &'static str = #completion;
        }
        #composition
    }
}
