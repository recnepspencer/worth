pub use super::super::{readback::ReadBinding, schema::*};
pub use worth_query_decl::facade::{
    application_query::*, application_resource::*, application_schema::*, worth_query_portable_type,
};

pub struct Resource;

// The Directory Home refusal court fills two accepted frames plus their
// envelope to exceed the 256 KiB Query obligation-frame limit.
pub const MAX_RESOURCE_FRAME_BYTES: usize = 128 * 1024;
pub use super::provider::ProviderRole;

worth_query_decl::facade::worth_query_disclosure_classification!(ResourceMetadataDisclosure);
worth_query_portable_type!(Resource => "capability-retention.resource.v1");

impl ApplicationResourceBinding<CapabilitySchema> for Resource {
    type Access = ReadBinding;
    type InputBinding = U64ApplicationValueBinding;
    type ResultBinding = U64ApplicationValueBinding;
    type FailureBinding = StringApplicationValueBinding;
    type Provider = ProviderRole;
    const IDENTITY: &'static str = "capability-retention.resource.v1";

    fn scope(_: &u64) -> <ReadBinding as ApplicationQueryBinding<CapabilitySchema>>::ScopeBinding {
        <super::super::readback::ReadRetention as ApplicationQueryIntent<CapabilitySchema>>::into_scope(super::super::readback::ReadRetention {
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

pub fn definition() -> ApplicationResourceDefinition<CapabilitySchema, Resource> {
    let mut disclosure = ApplicationQueryDisclosureContract::governed_by(
        ResourceMetadataDisclosure,
        super::metadata::ResourceDisclosure::reference(),
    );
    for facet in ApplicationResourceDisclosureFacet::ALL {
        disclosure = disclosure.disclose_resource_by(
            ApplicationResourceDisclosureRef::<Resource>::new(facet),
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
    .with_cancellation(ResourceCancellationPolicy {
        grace_period: Some(milliseconds(7)),
        ..ResourceCancellationPolicy::default()
    })
    .with_stale_after(ResourceStaleAfterPolicy::RuntimeStaleAfter {
        stale_after: milliseconds(50),
    })
    .with_revalidation(ResourceRevalidationPolicy::ExplicitOrStaleAfterFulfilled)
    .with_supersession(ResourceSupersessionPolicy::OverlappingGenerationCancelsOldHostWork)
    .with_observation(ResourceObservationPolicy::LifecycleOutputAndRetrySchedule)
    .with_output_continuity(ResourceOutputContinuityPolicy::KeepLastGood)
    .with_retention(ResourceRetentionPolicy::RetainAllTransitions)
    .with_diagnostics(ResourceDiagnosticsPolicy::RetainedOnly)
    .with_replay(ResourceReplayPolicy::IdenticalOnly)
}

fn milliseconds(value: u64) -> ResourcePolicyDuration {
    ResourcePolicyDuration::try_from(core::time::Duration::from_millis(value)).unwrap()
}
