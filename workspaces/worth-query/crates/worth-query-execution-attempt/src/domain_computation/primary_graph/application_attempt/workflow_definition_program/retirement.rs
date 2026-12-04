//! Definition retirement: remove one exact current pointer, keep history.
//!
//! Retirement stops new starts on the lineage. It never touches the retired
//! definition, its nodes, or instances pinned to it, so waiting work still
//! completes under the retained revision.

use crate::domain_computation::primary_graph::application_attempt::effect_program::model::EffectProgramCore;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
pub mod outcome;
use crate::domain_computation::primary_graph::application_attempt::check_request_live;
pub use outcome::{
    PerformedWorkflowDefinitionRetirement, PreparedWorkflowDefinitionRetirement,
    WorkflowDefinitionRetirementOutcome,
};

use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityMarkerIdentity,
    application_program::ApplicationWorkflowSpec,
    application_schema::ApplicationOperationMarkerIdentity,
};
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationWorkflowSpec,
};
use worth_relational::facade::identity::{EntityId, RelationId};

use super::super::{
    observe_adjacency, observe_field_value, WorthQueryApplicationAdjacencyDirection,
    WorthQueryApplicationEffectProgram, WorthQueryApplicationObservedFact,
    WorthQueryApplicationRealizedEffect, WorthQueryCompleteApplicationReadSet,
    WorthQueryProjectedApplicationMutation,
};
use super::lineage::{lineage_denial, lineage_identity_facts, text, CURRENT_DEFINITION_WORK_LIMIT};
use super::{denial, intent_identity, PublishedWorkflowDefinitionRef};
use crate::basis::WorthQueryProductBranchReadIdentity;
use crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

const LINEAGE_WORK_LIMIT: usize = 2;

pub fn materialize_workflow_definition_retirement<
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
    published: PublishedWorkflowDefinitionRef,
    selected_occurrence: &WorthQueryProductBranchReadIdentity,
) -> Result<
    PreparedWorkflowDefinitionRetirement<Schema, Operation, Input, Scope>,
    WorthQueryApplicationAttemptDenial,
>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
    Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    reads.deny_foreign_retirement::<Capability, Spec>(
        installed,
        &published,
        selected_occurrence,
    )?;
    let layout = reads.lease.layout.workflow().clone();
    let observed = reads.lease.handle().with_runtime(execution, |runtime| {
        observe_retirement::<Spec>(
            execution,
            runtime,
            reads.lease.snapshot(),
            &layout,
            &published,
        )
    })?;
    check_request_live(
        reads.admission.publication_request(),
        reads.admission.operation(),
    )?;
    reads.append_completed_facts(
        observed.facts,
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    )?;
    let program_revision = *installed.program_revision();
    let workflow_intent_identity =
        intent_identity::workflow_definition_retirement_identity::<Spec>(
            &published,
            &program_revision,
        )
        .map_err(|()| {
            denial(
                WorthQueryApplicationAttemptDenialKind::WorkflowDefinitionIntentIdentityUnavailable,
                reads.admission.operation(),
            )
        })?;
    // A definition that is no longer current emits nothing. Its false
    // currentness fact can never become true again, so the program either
    // resolves an exact replay or is stale; it never commits empty.
    let effects: Vec<_> = observed
        .current_relation
        .map(|relation_id| WorthQueryApplicationRealizedEffect::DeleteRelation { relation_id })
        .into_iter()
        .collect();
    Ok(PreparedWorkflowDefinitionRetirement {
        program: reads.into_platform_program(effects)?,
        program_revision,
        definition: published,
        workflow_intent_identity,
    })
}

impl<Schema, Operation, Input, Scope>
    WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
{
    /// The installed revision was checked against the selected occurrence;
    /// the leased read must observe that same occurrence, and the admitted
    /// operation must be the spec's authoring binding.
    fn deny_foreign_retirement<Capability, Spec>(
        &self,
        installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        published: &PublishedWorkflowDefinitionRef,
        selected_occurrence: &WorthQueryProductBranchReadIdentity,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        if published.branch() != self.lease.product().product_branch()
            || *selected_occurrence
                != WorthQueryProductBranchReadIdentity::from_observation(
                    self.lease.product().observation(),
                )
        {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::WorkflowDefinitionAffinityMismatch,
                self.admission.operation(),
            ));
        }
        if !installed.authoring_binding_matches::<Capability, Operation>()
            || self.admission.installed_capability_identity()
                != Some(*installed.authoring_capability_identity_bytes())
        {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::WorkflowDefinitionAuthorityMismatch,
                self.admission.operation(),
            ));
        }
        Ok(())
    }

    fn into_platform_program(
        self,
        effects: Vec<WorthQueryApplicationRealizedEffect>,
    ) -> Result<
        WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
        WorthQueryApplicationAttemptDenial,
    > {
        Ok(WorthQueryApplicationEffectProgram {
            savepoint_transaction: None,
            synchronous_outputs: Vec::new(),
            authored_stages: Vec::new(),
            producer_round_limits: crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::default_producer_round_bounds(),
            read_set: self,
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
        })
    }
}

struct ObservedWorkflowDefinitionRetirement {
    current_relation: Option<RelationId>,
    facts: Vec<WorthQueryApplicationObservedFact>,
}

fn observe_retirement<Spec: ApplicationWorkflowSpec>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    published: &PublishedWorkflowDefinitionRef,
) -> Result<ObservedWorkflowDefinitionRetirement, WorthQueryApplicationAttemptDenial> {
    let definition = published.entity_id();
    let spec_identity = Spec::IDENTITY;
    let subject = spec_identity.as_str();
    let content = text(published.content_identity().to_string());
    if observe_field_value(
        runtime,
        execution,
        snapshot,
        definition,
        layout.definition.entity_kind,
        &layout.definition.content_identity,
    )?
    .as_ref()
        != Some(&content)
    {
        return Err(denial(
            WorthQueryApplicationAttemptDenialKind::WorkflowDefinitionAffinityMismatch,
            subject,
        ));
    }
    let mut facts = vec![
        WorthQueryApplicationObservedFact::Entity {
            entity_id: definition,
            kind: layout.definition.entity_kind,
        },
        WorthQueryApplicationObservedFact::Field {
            entity_id: definition,
            kind: layout.definition.entity_kind,
            locator: layout.definition.content_identity.clone(),
            value: content,
        },
    ];
    let lineage = observe_lineage(
        execution, runtime, snapshot, layout, definition, subject, &mut facts,
    )?;
    let relations = observe_adjacency(
        runtime,
        execution,
        snapshot,
        layout.current_definition_relation,
        lineage,
        WorthQueryApplicationAdjacencyDirection::Outgoing,
        CURRENT_DEFINITION_WORK_LIMIT,
    )?
    .ok_or_else(|| lineage_denial(subject))?;
    let current_relation = match relations.as_slice() {
        [] => None,
        [current] => (current.to == definition).then_some(current.relation_id),
        _ => return Err(lineage_denial(subject)),
    };
    facts.push(
        WorthQueryApplicationObservedFact::WorkflowDefinitionCurrent {
            relation_kind: layout.current_definition_relation,
            lineage,
            expected_definition: definition,
            maximum_work_units: CURRENT_DEFINITION_WORK_LIMIT,
        },
    );
    if current_relation.is_some() {
        facts.push(WorthQueryApplicationObservedFact::Adjacency {
            relation_kind: layout.current_definition_relation,
            anchor: lineage,
            direction: WorthQueryApplicationAdjacencyDirection::Outgoing,
            maximum_work_units: CURRENT_DEFINITION_WORK_LIMIT,
            relations,
        });
    }
    Ok(ObservedWorkflowDefinitionRetirement {
        current_relation,
        facts,
    })
}

fn observe_lineage(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    definition: EntityId,
    subject: &str,
    facts: &mut Vec<WorthQueryApplicationObservedFact>,
) -> Result<EntityId, WorthQueryApplicationAttemptDenial> {
    let relations = observe_adjacency(
        runtime,
        execution,
        snapshot,
        layout.lineage_definition_relation,
        definition,
        WorthQueryApplicationAdjacencyDirection::Incoming,
        LINEAGE_WORK_LIMIT,
    )?
    .ok_or_else(|| lineage_denial(subject))?;
    let [relation] = relations.as_slice() else {
        return Err(lineage_denial(subject));
    };
    let lineage = relation.from;
    facts.push(WorthQueryApplicationObservedFact::Adjacency {
        relation_kind: layout.lineage_definition_relation,
        anchor: definition,
        direction: WorthQueryApplicationAdjacencyDirection::Incoming,
        maximum_work_units: LINEAGE_WORK_LIMIT,
        relations,
    });
    facts.push(WorthQueryApplicationObservedFact::Entity {
        entity_id: lineage,
        kind: layout.lineage.entity_kind,
    });
    facts.extend(lineage_identity_facts(
        runtime, execution, snapshot, layout, lineage, subject, subject,
    )?);
    Ok(lineage)
}
