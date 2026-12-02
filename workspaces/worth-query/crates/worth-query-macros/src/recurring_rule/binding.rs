//! The rule's runtime half: the fire invoker and the conditional binding a
//! program installs from `conditionals: Configuration { field: Rule }`.
use super::fire::FireLocals;
use super::RecurringRule;
use crate::facade_paths::{declaration, host};
use proc_macro2::TokenStream;
use quote::quote;

/// Projects the firing rule row, reschedules it on the installed interval and
/// advances its `fired_count` inside the fire commit.
pub(super) fn invoker(rule: &RecurringRule) -> TokenStream {
    let host = host();
    let (temporal, graph) = (
        quote!(#host::temporal_contribution),
        quote!(#host::primary_graph),
    );
    let RecurringRule {
        rule: name,
        schema,
        operation,
        entity,
        ..
    } = rule;
    let (rule_id, fired_count) = (rule.column("rule_id"), rule.column("fired_count"));
    let occurrence = quote!(#temporal::WorthQueryRecurringOccurrence);
    let failure = quote!(#graph::WorthQueryTemporalInvocationFailure);
    let kind = quote!(#graph::WorthQueryTemporalInvocationFailureKind);
    let target = quote!(#graph::WorthQueryInvariantMutationTarget<#schema, #entity>);
    let locals = FireLocals::new();
    let FireLocals {
        input,
        reader,
        firing,
        refused,
        effects,
    } = &locals;
    let super::fire::Fire {
        projection,
        prepare,
        unpack,
        apply,
    } = super::fire::emit(rule, &temporal, &kind, target, &locals);
    quote! {
        impl #graph::WorthQueryTemporalOperationInvoker<#schema, #operation, #occurrence, #entity>
            for #temporal::WorthQueryRecurringInvoker<#name>
        {
            const SEMANTIC_IDENTITY: &'static str =
                <#name as #temporal::WorthQueryRecurringRuleIdentity>::INVOKER;
            type Projection = #projection;

            fn project(
                &self,
                #input: &#occurrence,
                #reader: &mut #graph::WorthQueryApplicationOperationInvariantProjectionReader<
                    '_, '_, #schema, #operation,
                >,
                _: &#graph::WorthQueryInvariantEntityIdentity<#schema, #entity>,
            ) -> ::core::result::Result<Self::Projection, #failure> {
                let #firing = #reader
                    .resolve_entity(#rule_id, ::core::clone::Clone::clone(&#input.rule_id))
                    .map_err(|cause| #temporal::recurring_invocation_failure(
                        #kind::ProjectionRejected, cause,
                    ))?;
                #reader
                    .decision_field(&#firing, #fired_count)
                    .map_err(|cause| #temporal::recurring_invocation_failure(
                        #kind::ProjectionRejected, cause,
                    ))?;
                let #refused = |cause| #temporal::recurring_invocation_failure(
                    #kind::ProjectionRejected, cause,
                );
                #prepare
            }

            fn next_occurrence_on_schedule(
                &self,
                input: &#occurrence,
                _: &Self::Projection,
                schedule: &#graph::WorthQueryTemporalOccurrenceSchedule,
                next_revision: u64,
            ) -> ::core::result::Result<#graph::WorthQueryTemporalOccurrenceOutcome<#occurrence>, #failure> {
                #temporal::recurring_next_occurrence_with_schedule(input, schedule, next_revision)
            }

            fn apply(
                &self,
                #input: #occurrence,
                #firing: Self::Projection,
                #effects: &mut #graph::WorthQueryApplicationEffectProgramBuilder<
                    #schema, #operation, #occurrence, #entity,
                >,
            ) -> ::core::result::Result<(), #failure> {
                #unpack
                let #firing = #effects.projected_entity(&#firing).map_err(|cause| {
                    #temporal::recurring_invocation_failure(#kind::InvocationRejected, cause)
                })?;
                #apply
            }
        }
    }
}

/// Installs the rule's caller-pumped clock, reconstruction query, projector,
/// owner and invoker as one desktop temporal operation.
pub(super) fn conditional(rule: &RecurringRule) -> TokenStream {
    let (decl, host) = (declaration(), host());
    let (temporal, graph, contribution) = (
        quote!(#host::temporal_contribution),
        quote!(#host::primary_graph),
        quote!(#host::application_contribution),
    );
    let RecurringRule {
        rule: name,
        schema,
        identity,
        operation,
        context,
        entity,
        query,
        hub,
        ..
    } = rule;
    let [rule_id, revision, lifecycle, due_ns] =
        ["rule_id", "revision", "lifecycle", "due_ns"].map(|field| rule.column(field));
    let (clock_source, timeline) = (rule.part("clock-source"), rule.part("timeline"));
    let node = quote!(#temporal::WorthQueryRecurringNode<#name>);
    let clock = quote!(#temporal::WorthQueryRecurringClock<#name>);
    let model = quote!(#decl::application_schema);
    quote! {
        impl #contribution::WorthQueryApplicationConditionalBinding<#schema> for #name {
            type Configuration = #temporal::WorthQueryRecurringConfig;
            type Installed = #temporal::WorthQueryInstalledDesktopTemporalClock<#schema, #node, #clock>;
            type Operation = #operation;
            const IDENTITY: &'static str = #identity;

            fn package_contract(
                declaration: &#model::ErasedApplicationSchemaDeclaration,
            ) -> ::core::result::Result<
                #contribution::WorthQueryApplicationConditionalPackageContract,
                #contribution::WorthQueryOutputReadinessContractDenial,
            > {
                let node = <#node>::reference().map_err(|denial| {
                    #contribution::WorthQueryOutputReadinessContractDenial::from_detail(
                        ::std::string::ToString::to_string(denial.detail()),
                    )
                })?;
                Self::__worth_recurring_node_spec().package_contract(
                    declaration,
                    #operation::reference(),
                    node,
                )
            }

            fn install(
                configuration: Self::Configuration,
                _: &#contribution::WorthQueryApplicationConditionalProducerAccess<'_, #schema>,
                installation: &mut #graph::WorthQueryConditionalApplicationRuntimeInstallation<#schema>,
            ) -> ::core::result::Result<Self::Installed, #graph::WorthQueryConditionalRuntimeInstallationDenial> {
                use #temporal::recurring_installation_denial as refused;
                let declaration = <#schema as #model::ApplicationSchema>::declaration()
                    .map_err(|cause| refused("schema declaration", cause))?;
                let conditional_binding = Self::__worth_recurring_node_spec()
                    .conditional_binding(declaration.erased(), #operation::reference())
                    .map_err(|cause| refused("conditional binding", cause))?;
                let node = <#node>::reference().map_err(|cause| refused("node", cause))?;
                let bounds = configuration
                    .intent_bounds()
                    .map_err(|cause| refused("intent bounds", cause))?;
                let principal_source = configuration
                    .admit_owner::<#schema, Self>(installation.installed_schema())
                    .map_err(|cause| refused("owner admission", cause))?;
                let (clock_source, _) = #temporal::WorthQueryDesktopClockSource::<#clock>::new(
                    #host::domain::WorthQueryClockSourceIdentity::declare(#clock_source)
                        .map_err(|cause| refused("clock source identity", cause))?,
                    #host::domain::WorthQueryClockTimelineIdentity::declare(#timeline)
                        .map_err(|cause| refused("clock timeline identity", cause))?,
                    #host::domain::WorthQueryClockCoordinate::from_nanoseconds(0),
                );
                #temporal::install_desktop_temporal_clock_operation(
                    installation,
                    #temporal::WorthQueryDesktopTemporalBindingSpec {
                        operation: #operation::reference(),
                        conditional_binding,
                        node,
                        predicate: #temporal::WorthQueryAlwaysReadyTemporalPredicate,
                        clock_source,
                        parameters: #decl::application_query::ApplicationQueryParameterSet::new(),
                        projector: #temporal::WorthQueryRecurringProjector::<Self>::default(),
                        bounds,
                        principal_binding:
                            <#context as #model::ApplicationBindingContext<#schema>>::principal_binding(),
                        principal_source,
                        scope_field: #rule_id,
                        scope_value: ::std::string::String::from(#hub),
                        invoker: #temporal::WorthQueryRecurringInvoker::<Self>::default(),
                        identity_field: #rule_id,
                        revision_field: #revision,
                        lifecycle_field: #lifecycle,
                        active_lifecycle: #temporal::WorthQueryRecurringLifecycle::Active,
                        completed_lifecycle: #temporal::WorthQueryRecurringLifecycle::Completed,
                        due_field: #graph::WorthQueryTemporalDueField::new(#due_ns),
                        authorization: #graph::WorthQueryPublicTemporalOperationAuthorization,
                        query_authorization: #graph::WorthQueryPublicTemporalQueryAuthorization,
                        _marker: ::std::marker::PhantomData::<fn() -> (#clock, #query, #entity, #entity)>,
                    },
                )
                .map_err(|denial| match denial {
                    #temporal::WorthQueryDesktopTemporalInstallationDenial::RuntimeInstallation(denial) => denial,
                    other => refused("temporal operation", other),
                })
            }
        }
    }
}
