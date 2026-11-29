pub use super::super::{readback::ReadBinding, schema::*};
pub use worth_query_decl::facade::{
    application_query::*, application_resource::*, application_schema::*, worth_query_portable_type,
};

// The Directory Home refusal court fills two accepted frames plus their
// envelope to exceed the 256 KiB Query obligation-frame limit.
pub const MAX_RESOURCE_FRAME_BYTES: usize = 128 * 1024;
pub use super::provider::ProviderRole;

worth_query_decl::facade::worth_query_disclosure_classification!(ResourceMetadataDisclosure);
macro_rules! resource_binding {
    ($binding:ident, $identity:literal) => {
        pub struct $binding;
        worth_query_portable_type!($binding => $identity);

        impl ApplicationResourceBinding<CapabilitySchema> for $binding {
            type Access = ReadBinding;
            type InputBinding = U64ApplicationValueBinding;
            type ResultBinding = U64ApplicationValueBinding;
            type FailureBinding = StringApplicationValueBinding;
            type Provider = ProviderRole;
            const IDENTITY: &'static str = $identity;

            fn scope(_: &u64) -> <ReadBinding as ApplicationQueryBinding<CapabilitySchema>>::ScopeBinding {
                ApplicationQueryIntent::<CapabilitySchema>::into_scope(super::super::readback::ReadRetention {
                    identity: DOCUMENT_IDENTITY.to_owned(),
                })
            }

            fn parameters(
                _: &u64,
            ) -> ApplicationQueryParameterSet<
                <ReadBinding as ApplicationQueryBinding<CapabilitySchema>>::Query,
            > {
                ApplicationQueryParameterSet::new()
            }
        }
    };
}

resource_binding!(Resource, "capability-retention.resource.v1");
resource_binding!(
    HideAfterTimeoutResource,
    "capability-retention.resource.v1.hide-after-timeout"
);
resource_binding!(
    HideAfterSupersessionResource,
    "capability-retention.resource.v1.hide-after-supersession"
);

resource_binding!(
    DependencyResource,
    "capability-retention.resource.v1.dependency"
);
resource_binding!(
    HiddenDependencyResource,
    "capability-retention.resource.v1.hidden-dependency"
);

pub fn dependency_definition<Binding: ApplicationResourceBinding<CapabilitySchema>>(
    continuity: ResourceOutputContinuityPolicy,
) -> ApplicationResourceDefinition<CapabilitySchema, Binding> {
    let definition = definition::<Binding>(continuity);
    let mut policies = definition.policies().clone();
    policies.stale_after = ResourceStaleAfterPolicy::Disabled;
    policies.revalidation = ResourceRevalidationPolicy::ExplicitOrDependencyChange;
    definition
        .with_policies(policies)
        .expect("dependency-driven resource policies")
}

pub fn definition<Binding: ApplicationResourceBinding<CapabilitySchema>>(
    output_continuity: ResourceOutputContinuityPolicy,
) -> ApplicationResourceDefinition<CapabilitySchema, Binding> {
    let mut disclosure = ApplicationQueryDisclosureContract::governed_by(
        ResourceMetadataDisclosure,
        super::metadata::ResourceDisclosure::reference(),
    );
    for facet in ApplicationResourceDisclosureFacet::ALL {
        disclosure = disclosure.disclose_resource_by(
            ApplicationResourceDisclosureRef::<Binding>::new(facet),
            ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(1).unwrap(),
            ApplicationQueryInfluenceContract::permit(facet.required_influences().iter().copied()),
        );
    }
    ApplicationResourceDefinition::request_response(
        ApplicationResourceFixedDelayRetry {
            maximum_attempts: core::num::NonZeroU32::new(3).unwrap(),
            delay: core::time::Duration::from_millis(2),
        },
        core::time::Duration::from_millis(5),
        ApplicationResourceLimits {
            maximum_live: 2,
            maximum_retained_results: 1,
            ingress_slots_per_request: 2,
            maximum_input_bytes: 32,
            maximum_frame_bytes: MAX_RESOURCE_FRAME_BYTES as u64,
        },
        ApplicationResourceAuthorization::public().require(
            ApplicationResourceAction::Advance,
            super::action_authorization::AdvanceResource::reference(),
        ),
        disclosure,
    )
    .unwrap()
    .with_retry(ResourceRetryPolicy {
        maximum_attempts: core::num::NonZeroU32::new(3).unwrap(),
        backoff: ResourceRetryBackoff::ExponentialBackoff {
            initial_delay: milliseconds(2),
            multiplier: 2,
        },
        deterministic_jitter: Some(milliseconds(1)),
    })
    .unwrap()
    .with_cancellation(ResourceCancellationPolicy {
        grace_period: Some(milliseconds(7)),
        ..ResourceCancellationPolicy::default()
    })
    .unwrap()
    .with_stale_after(ResourceStaleAfterPolicy::RuntimeStaleAfter {
        stale_after: milliseconds(50),
    })
    .unwrap()
    .with_revalidation(ResourceRevalidationPolicy::ExplicitOrStaleAfterFulfilled)
    .unwrap()
    .with_supersession(ResourceSupersessionPolicy::OverlappingGenerationCancelsOldHostWork)
    .unwrap()
    .with_observation(ResourceObservationPolicy::LifecycleOutputAndRetrySchedule)
    .unwrap()
    .with_output_continuity(output_continuity)
    .unwrap()
    .with_retention(ResourceRetentionPolicy::RetainAllTransitions)
    .unwrap()
    .with_diagnostics(ResourceDiagnosticsPolicy::RetainedOnly)
    .unwrap()
    .with_replay(ResourceReplayPolicy::IdenticalOnly)
    .unwrap()
}

fn milliseconds(value: u64) -> ResourcePolicyDuration {
    ResourcePolicyDuration::try_from(core::time::Duration::from_millis(value)).unwrap()
}
