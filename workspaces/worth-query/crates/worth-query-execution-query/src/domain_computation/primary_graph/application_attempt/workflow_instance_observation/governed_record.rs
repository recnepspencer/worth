//! Read-only reconstruction of a located record, never a command eligibility check.
use super::*;
use crate::domain_computation::primary_graph::workflow::observed_state::WorthQueryWorkflowObservedState as State;
use worth_query_execution_attempt::facade::read_denial::WorthQueryWorkflowReadDenial as Denial;
use worth_query_installation::facade::WorthQueryApplicationWorkflowResourceCeiling;

pub struct WorkflowRecord {
    pub state: State,
    pub instance: EntityId,
    pub lineage: EntityId,
    pub subject: EntityId,
    pub original_start_revision:
        worth_query_declaration::facade::application_program::ApplicationProgramRevision,
    pub occurrence: u64,
    pub live: bool,
    pub history: ReadOnlyWorkflowHistory,
    pub dependencies: worth_execution::ExecutionArray<EntityId>,
    pub reference: Option<PublishedWorkflowInstanceRef>,
}
/// Capability admission and full subject/Spec validation occur before this native record read.
pub fn observe<Schema>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    branch: crate::basis::WorthQueryProductBranch,
    instance: EntityId,
    is_current_observation: bool,
    lineage: EntityId,
    revision: &worth_query_declaration::facade::application_program::ApplicationProgramRevision,
    support: &crate::domain_computation::primary_graph::program_occurrence::WorthQueryInstalledProgramSupport<Schema>,
    resources: WorthQueryApplicationWorkflowResourceCeiling,
) -> Result<WorkflowRecord, Denial> {
    // Historical data is decoded against the admitted roster, NOT re-authorized as active.
    let original_start_revision=crate::domain_computation::primary_graph::workflow::instance::start_provenance::read(
        execution,runtime,snapshot,layout,instance,support).map_err(|cause| {
            use crate::domain_computation::primary_graph::workflow::instance::start_provenance::StartProvenanceReadDenial as Native;
            match cause {Native::Corrupt=>Denial::Corrupt,Native::UnsupportedProtocol(version)=>Denial::UnsupportedInstanceProtocol(version),Native::Execution(cause)=>Denial::Relational(cause)}
        })?;
    let kind = layout.instance.entity_kind;
    let mut facts = Vec::new();
    let state = exact_u64(
        execution,
        runtime,
        snapshot,
        instance,
        kind,
        &layout.instance.state,
        &mut facts,
    )
    .map_err(Denial::Execution)?;
    let persisted_state =
        WorkflowInstanceState::from_persisted_tag(state).ok_or(Denial::Corrupt)?;
    let state = match persisted_state {
        WorkflowInstanceState::Ready => State::Ready,
        WorkflowInstanceState::Completed => State::Completed,
        WorkflowInstanceState::Cancelled => State::Cancelled,
        WorkflowInstanceState::Migrated => State::Migrated,
        WorkflowInstanceState::Terminated => State::Terminated,
        WorkflowInstanceState::DeadlineElapsed => State::DeadlineElapsed,
    };
    let occurrence = exact_u64(
        execution,
        runtime,
        snapshot,
        instance,
        kind,
        &layout.instance.branch_occurrence,
        &mut facts,
    )
    .map_err(Denial::Execution)?;
    let memberships = adjacency_with_kind(
        execution,
        runtime,
        snapshot,
        layout.live_instance_lineage_relation,
        instance,
        2,
        "workflow live membership unavailable",
        &mut facts,
    )
    .map_err(Denial::Execution)?;
    let live = match memberships.as_slice() {
        [] => false,
        [target] if *target == lineage => true,
        _ => return Err(Denial::Corrupt),
    };
    if live && !persisted_state.permits_live_membership() {
        return Err(Denial::Corrupt);
    }
    let reference = if is_current_observation && live && occurrence == branch.occurrence_ordinal() {
        let recorded = observe_field_value(
            runtime,
            execution,
            snapshot,
            instance,
            kind,
            &layout.instance.program_revision,
        )
        .map_err(Denial::Relational)?;
        if recorded != Some(text(revision.to_string())) {
            return Err(Denial::PolicyMismatch);
        }
        let content = observe_field_value(
            runtime,
            execution,
            snapshot,
            instance,
            kind,
            &layout.instance.definition_content_identity,
        )
        .map_err(Denial::Relational)?;
        let Some(content) = (content).as_ref().and_then(|value| value.raw_text()) else {
            return Err(Denial::Corrupt);
        };
        let content = worth_query_declaration::facade::application_program::ApplicationWorkflowDefinitionContentIdentity::from_recorded(content).ok_or(Denial::Corrupt)?;
        let definitions = adjacency_with_kind(
            execution,
            runtime,
            snapshot,
            layout.instance_definition_relation,
            instance,
            2,
            "workflow definition unavailable",
            &mut facts,
        )
        .map_err(Denial::Execution)?;
        let [definition] = definitions.as_slice() else {
            return Err(Denial::Corrupt);
        };
        let owner = observe_adjacency(
            runtime,
            execution,
            snapshot,
            layout.lineage_definition_relation,
            *definition,
            WorthQueryApplicationAdjacencyDirection::Incoming,
            2,
        )
        .map_err(Denial::Execution)?
        .ok_or(Denial::BasisUnavailable)?;
        let [owner] = owner.as_slice() else {
            return Err(Denial::Corrupt);
        };
        if owner.from != lineage {
            return Err(Denial::Corrupt);
        }
        let recorded_content = observe_field_value(
            runtime,
            execution,
            snapshot,
            *definition,
            layout.definition.entity_kind,
            &layout.definition.content_identity,
        )
        .map_err(Denial::Relational)?;
        if recorded_content != Some(text(content.to_string())) {
            return Err(Denial::Corrupt);
        }
        let path = super::governed_start_path::observe(
            execution,
            runtime,
            snapshot,
            layout,
            instance,
            *definition,
            usize::from(resources.maximum_definition_nodes()),
            &mut facts,
        )?;
        Some(PublishedWorkflowInstanceRef::observed_current(
            branch,
            instance,
            *definition,
            content,
            original_start_revision,
            path,
        ))
    } else {
        None
    };
    let subject =
        super::subject::read_subject(execution, runtime, snapshot, layout, instance, &mut facts)
            .map_err(Denial::Execution)?;
    let history = read_only::observe_read_only_history(
        execution,
        runtime,
        snapshot,
        layout,
        instance,
        resources.maximum_retained_transitions_per_instance() as usize,
        resources.history_reconstruction_budget(),
    )
    .map_err(Denial::Execution)?;
    let dependencies = super::read_dependencies::observe(
        execution, runtime, snapshot, layout, instance, lineage, &history,
    )?;
    Ok(WorkflowRecord {
        dependencies,
        state,
        instance,
        lineage,
        subject,
        original_start_revision,
        occurrence,
        live,
        history,
        reference,
    })
}

mod court_doors_for_test {
    use super::*;

    impl WorkflowRecord {
        #[doc(hidden)]
        pub fn original_start_revision_for_test(
            &self,
        ) -> &worth_query_declaration::facade::application_program::ApplicationProgramRevision
        {
            &self.original_start_revision
        }
    }

    impl WorkflowRecord {
        #[doc(hidden)]
        pub fn reference_for_test(&self) -> &Option<PublishedWorkflowInstanceRef> {
            &self.reference
        }
    }

    impl WorkflowRecord {
        #[doc(hidden)]
        pub fn subject_for_test(&self) -> &EntityId {
            &self.subject
        }
    }
}
