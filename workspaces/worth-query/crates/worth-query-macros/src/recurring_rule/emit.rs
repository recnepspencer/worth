//! The rule's schema-facing declaration: its fire operation, authorization,
//! write markers, identity, row and registration, and the initial-state seeders.
use super::{FireAuthorization, RecurringRule};
use crate::facade_paths::{declaration, fragment, host};
use proc_macro2::TokenStream;
use quote::quote;

pub(super) fn schema_items(rule: &RecurringRule) -> syn::Result<TokenStream> {
    let (decl, host, frag) = (declaration(), host(), fragment());
    let temporal = quote!(#host::temporal_contribution);
    let RecurringRule {
        rule: name,
        visibility,
        schema,
        operation,
        row,
        ..
    } = rule;
    let scalars = rule.bindings.as_ref().map(|bindings| {
        quote! {
            impl #frag::Scalar<#temporal::WorthQueryRecurringLifecycle> for #bindings {
                type Binding = #temporal::WorthQueryRecurringLifecycleBinding;
            }
            impl #frag::Scalar<#temporal::WorthQueryRecurringGate> for #bindings {
                type Binding = #temporal::WorthQueryRecurringGateBinding;
            }
        }
    });
    let model = quote!(#decl::application_schema);
    let (mode, authorization) = match &rule.authorization {
        FireAuthorization::PrincipalOnly => {
            (quote!(#model::PrincipalOnly), quote!(principal_only: [];))
        }
        FireAuthorization::Abilities(list) => (
            quote!(#model::RequiresAbilities<(#(#list,)*)>),
            quote!(requires_abilities: [#(#list),*];),
        ),
    };
    let reads = [
        "rule_id",
        "revision",
        "due_ns",
        "interval_ns",
        "max_fires",
        "fired_count",
        "lifecycle",
    ]
    .map(|field| rule.column(field));
    let writes = ["revision", "due_ns", "fired_count", "lifecycle"].map(|field| rule.column(field));
    let hook_access = &rule.access;
    let access = quote! {
        read_fields: [#(#reads),*];
        writes: [#(#writes),*];
        #hook_access
    };
    let (node, clock, projector) = (rule.part("due"), rule.part("clock"), rule.part("projector"));
    let (invoker, owner) = (rule.part("invoker"), rule.part("owner"));
    let copied = [
        "revision",
        "due_ns",
        "interval_ns",
        "max_fires",
        "fired_count",
    ]
    .map(|field| syn::Ident::new(field, proc_macro2::Span::call_site()));
    let seeders = seeders(rule);
    Ok(quote! {
        #scalars
        #decl::worth_query_operation!(@recurring
            #visibility #operation for #schema,
            input #temporal::WorthQueryRecurringOccurrenceBinding;
            authorization { #authorization };
            write_markers #decl::__worth_query_access_write_markers;
            access { #access }
        );
        impl #model::ApplicationOperationAuthorization<#schema> for #operation {
            type Mode = #mode;
        }
        impl #temporal::WorthQueryRecurringRuleIdentity for #name {
            const NODE: &'static str = #node;
            const CLOCK: &'static str = #clock;
            const PROJECTOR: &'static str = #projector;
            const INVOKER: &'static str = #invoker;
            const PRINCIPAL_SOURCE: &'static str = #owner;
        }
        impl #temporal::WorthQueryRecurringRow for #row {
            fn occurrence(&self) -> #temporal::WorthQueryRecurringOccurrence {
                #temporal::WorthQueryRecurringOccurrence {
                    rule_id: ::core::clone::Clone::clone(&self.rule_id),
                    #(#copied: self.#copied,)*
                }
            }
            fn lifecycle(&self) -> #temporal::WorthQueryRecurringLifecycle {
                self.lifecycle
            }
        }
        impl #frag::Registration<#schema> for #name {
            fn register(
                builder: #model::ApplicationSchemaDeclarationBuilder<#schema>,
            ) -> ::core::result::Result<
                #model::ApplicationSchemaDeclarationBuilder<#schema>,
                #model::ApplicationSchemaDeclarationDenial,
            > {
                let op = #operation::reference();
                ::core::result::Result::Ok(builder
                    .declared_operation(op.definition().no_external_effect().no_aftermath().finish())
                    .operation_projection_work_budget(op, 16))
            }
        }
        #seeders
    })
}

/// The node spec, `seed_hub` and `seed_rule` on the rule marker.
fn seeders(rule: &RecurringRule) -> TokenStream {
    let host = host();
    let (temporal, graph) = (
        quote!(#host::temporal_contribution),
        quote!(#host::primary_graph),
    );
    let RecurringRule {
        rule: name,
        visibility,
        schema,
        entity,
        link,
        hub,
        ..
    } = rule;
    let [rule_id, revision, due_ns, interval_ns, max_fires, fired_count, lifecycle, gate] = [
        "rule_id",
        "revision",
        "due_ns",
        "interval_ns",
        "max_fires",
        "fired_count",
        "lifecycle",
        "gate",
    ]
    .map(|field| rule.column(field));
    let (fire, family) = (rule.part("fire"), rule.part("temporal"));
    let denial = quote!(#graph::WorthQueryPrimaryGraphInstallationDenial);
    quote! {
        impl #name {
            fn __worth_recurring_node_spec() -> #temporal::WorthQueryDesktopTemporalNodeSpec {
                #temporal::WorthQueryDesktopTemporalNodeSpec::from_fields(
                    #fire,
                    1,
                    <Self as #temporal::WorthQueryRecurringRuleIdentity>::NODE,
                    #rule_id,
                    #gate,
                    #family,
                )
            }

            fn __worth_recurring_seed_key<Entity>(
                key: ::std::string::String,
            ) -> ::core::result::Result<#graph::WorthQueryApplicationEntityKey<#schema, Entity>, #denial> {
                #graph::WorthQueryApplicationEntityKey::new(key.clone()).map_err(|_| {
                    #denial::new(#graph::WorthQueryPrimaryGraphInstallationDenialKind::NativeInitialInputsRejected, key)
                })
            }

            /// Creates the hub rule row that scopes every rule; call it once
            /// from the Home's initial-state seeder.
            #visibility fn seed_hub(
                bootstrap: &mut #graph::WorthQueryPrimaryGraphBootstrap<#schema>,
            ) -> ::core::result::Result<(), #denial> {
                let key = Self::__worth_recurring_seed_key(::std::string::String::from(#hub))?;
                bootstrap.bind_entity(
                    #graph::WorthQueryApplicationEntitySeed::new(<#entity>::reference(), key)
                        .field(#rule_id, ::std::string::String::from(#hub))
                        .field(#revision, 0_u64)
                        .field(#due_ns, 0_u64)
                        .field(#interval_ns, 0_u64)
                        .field(#max_fires, 0_u64)
                        .field(#fired_count, 0_u64)
                        .field(#lifecycle, #temporal::WorthQueryRecurringLifecycle::Hub)
                        .field(#gate, #temporal::WorthQueryRecurringGate::Ready),
                )
            }

            /// Creates one active rule under the hub, due at `occurrence`; call
            /// it from the Home's initial-state seeder after [`Self::seed_hub`].
            #visibility fn seed_rule(
                bootstrap: &mut #graph::WorthQueryPrimaryGraphBootstrap<#schema>,
                occurrence: &#temporal::WorthQueryRecurringOccurrence,
            ) -> ::core::result::Result<(), #denial> {
                let id = &occurrence.rule_id;
                if id == #hub {
                    return ::core::result::Result::Err(#denial::new(
                        #graph::WorthQueryPrimaryGraphInstallationDenialKind::NativeInitialInputsRejected,
                        ::std::format!("recurring rule `{id}` names the hub"),
                    ));
                }
                let key = || Self::__worth_recurring_seed_key(::std::format!("rule:{id}"));
                bootstrap.bind_entity(
                    #graph::WorthQueryApplicationEntitySeed::new(<#entity>::reference(), key()?)
                        .field(#rule_id, ::core::clone::Clone::clone(id))
                        .field(#revision, occurrence.revision)
                        .field(#due_ns, occurrence.due_ns)
                        .field(#interval_ns, occurrence.interval_ns)
                        .field(#max_fires, occurrence.max_fires)
                        .field(#fired_count, occurrence.fired_count)
                        .field(#lifecycle, #temporal::WorthQueryRecurringLifecycle::Active)
                        .field(#gate, #temporal::WorthQueryRecurringGate::Ready),
                )?;
                bootstrap.bind_relation(#graph::WorthQueryApplicationRelationSeed::new(
                    <#link>::reference(),
                    ::std::format!("recurrence:{id}"),
                    Self::__worth_recurring_seed_key(::std::string::String::from(#hub))?,
                    key()?,
                ))
            }
        }
    }
}
