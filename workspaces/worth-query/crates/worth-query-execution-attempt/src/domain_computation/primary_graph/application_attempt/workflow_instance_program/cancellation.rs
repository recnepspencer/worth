//! An explicit cancellation ends a live instance where it stands. It is not
//! rollback: every effect the instance performed remains, and the outcome
//! reports each one. A cancellation prepared before a step settles goes stale,
//! and a step admitted before the cancellation commits goes stale in turn.

use crate::domain_computation::primary_graph::application_attempt::effect_program::model::EffectProgramCore;

pub mod publication;
use crate::domain_computation::primary_graph::application_attempt::check_request_live;
pub use publication::{
    PerformedWorkflowInstanceCancellation, PreparedWorkflowInstanceCancellation,
    WorkflowInstanceCancellationOutcome,
};

pub mod close;
pub mod recorded;

use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityMarkerIdentity,
    application_program::ApplicationWorkflowSpec,
    application_schema::ApplicationOperationMarkerIdentity,
};
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationWorkflowSpec,
};

use super::super::workflow_instance_observation::instance_binding::deny_ended_with_deadline;
use super::super::{
    WorthQueryApplicationEffectProgram, WorthQueryCompleteApplicationReadSet,
    WorthQueryProjectedApplicationMutation,
};
use super::{intent_identity, PublishedWorkflowInstanceRef};
use close::ClosedWorkflowInstance;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

const HISTORY: WorthQueryApplicationAttemptDenialKind =
    WorthQueryApplicationAttemptDenialKind::WorkflowInstanceHistoryUnavailable;

fn maximum_transitions<Schema, Spec>(
    installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
) -> usize
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    usize::try_from(
        installed
            .resources()
            .maximum_retained_transitions_per_instance(),
    )
    .unwrap_or(usize::MAX)
}

pub fn materialize_workflow_instance_cancellation<
    Capability,
    Spec,
    Schema,
    Operation,
    Input,
    Scope,
>(
    mut reads: WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
    instance: PublishedWorkflowInstanceRef,
    cancel_key_identity: [u8; 32],
) -> Result<
    PreparedWorkflowInstanceCancellation<Schema, Operation, Input, Scope>,
    WorthQueryApplicationAttemptDenial,
>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
    Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    let branch = reads.lease.product().product_branch();
    // The start capability authorizes ending what it started, on the
    // branch whose copy the request ends.
    reads.authorize_instance_start::<Capability, Spec>(installed, branch)?;
    if instance.branch() != branch {
        return Err(WorthQueryApplicationAttemptDenial::new(
            WorthQueryApplicationAttemptDenialKind::WorkflowInstanceAffinityMismatch,
            reads.admission.operation(),
        ));
    }
    let (identity, intent_identity) = intent_identity::cancellation_identity(
        instance.entity_id(),
        branch.occurrence_ordinal(),
        cancel_key_identity,
    )
    .map_err(|()| {
        WorthQueryApplicationAttemptDenial::new(
            WorthQueryApplicationAttemptDenialKind::WorkflowInstanceIntentIdentityUnavailable,
            reads.admission.operation(),
        )
    })?;
    let layout = reads.lease.layout.workflow().clone();
    let snapshot = reads.lease.snapshot();
    // The exact replay resolves before the definition is read; any other
    // request for an ended instance is refused by name.
    let recorded = reads.lease.handle().with_runtime(execution, |runtime| {
        let recorded = recorded::observe_recorded_cancellation(
            execution,
            runtime,
            snapshot,
            &layout,
            instance.entity_id(),
            &identity,
            maximum_transitions(installed),
            installed.resources().history_reconstruction_budget(),
        )?;
        if recorded.is_none() {
            deny_ended_with_deadline(
                execution,
                runtime,
                snapshot,
                &layout,
                instance.entity_id(),
                true,
            )?;
        }
        Ok::<_, WorthQueryApplicationAttemptDenial>(recorded)
    })?;
    let ClosedWorkflowInstance {
        effects,
        performed,
        facts,
    } = match recorded {
        Some((performed, facts)) => ClosedWorkflowInstance {
            effects: Vec::new(),
            performed,
            facts,
        },
        None => reads
            .close_live_workflow_instance(execution, installed, &layout, &instance, &identity)?,
    };
    check_request_live(
        reads.admission.publication_request(),
        reads.admission.operation(),
    )?;
    reads.append_completed_facts(
        facts,
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    )?;

    Ok(PreparedWorkflowInstanceCancellation {
        program_revision: *installed.program_revision(),
        instance,
        cancellation_identity: identity,
        intent_identity,
        cancellation_identity_locator: layout.instance.cancellation_identity.clone(),
        performed: performed.into_iter().map(|effect| effect.path).collect(),
        program: WorthQueryApplicationEffectProgram {
            savepoint_transaction: None,
            synchronous_outputs: Vec::new(),
        authored_stages: Vec::new(),
        producer_round_limits: crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::default_producer_round_bounds(),
            read_set: reads,
            inbound_completion: None,

            core: EffectProgramCore {
                effects,
                conditional_definition: None,
                effect_posture: crate::domain_computation::provider_session::WorthQueryApplicationEffectPosture::Platform,
                persistent_names: Default::default(),
                output_correspondence: Default::default(),
                retain_output_demand_observation: false,
                retain_client_observation: false,
                producer_required_invariants: &[],
                output_currentness_facts: None,
            content_attachments: Default::default(),
            },
        },
    })
}
