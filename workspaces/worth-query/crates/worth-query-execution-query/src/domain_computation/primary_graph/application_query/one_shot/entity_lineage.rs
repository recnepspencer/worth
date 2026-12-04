//! Exact entity lineage through the governed history subject and metadata decisions.
use std::collections::{BTreeMap, BTreeSet};
use worth_query_declaration::facade::application_query::{
    ApplicationHistoryQueryBinding, ApplicationHistoryTarget, ApplicationQueryObservableInfluence,
};
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_installation::facade::WorthQueryInstalledGraphReadContract;
use worth_relational::facade::{
    change_source::RelationalObservationReadDenial,
    identity::{EntityId, LineageId},
    mvcc::RelationalBranchObservation,
    runtime::RelationalRuntime,
};

use super::*;
use crate::domain_computation::primary_graph::application_query::{
    authorized_read::execute_authorized_read_with_access,
    disclosure::WorthQueryApplicationQueryGovernance,
    history::{
        SubjectQuery, SubjectResult, WorthQueryAdmittedApplicationHistoryCapture,
        WorthQueryApplicationHistoryDenial as Denial,
    },
    projection::WorthQueryApplicationDisclosedProjectionTree,
    read_execution::relational_read_denial,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationHistoryCaptureLimits;

/// Resolution over the disclosed entity cohort at one exact product observation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorthQueryEntityLineage {
    pub entity: EntityId,
    pub lineage: LineageId,
    /// Resolved lineage identities whose entities are also disclosed in this cohort.
    pub resolved: Vec<LineageId>,
}

/// Disclosed subjects and their decoded projections at the same exact pin.
pub struct WorthQueryEntityLineageRead<Row> {
    pub subjects: Vec<(WorthQueryEntityLineage, Row)>,
}

#[derive(Clone, Copy)]
pub enum WorthQueryEntityLineagePurpose {
    Audit,
    Preview,
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn execute_application_entity_lineage<History>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        capture: WorthQueryAdmittedApplicationHistoryCapture<'_, Schema, History>,
        purpose: WorthQueryEntityLineagePurpose,
    ) -> Result<WorthQueryEntityLineageRead<SubjectResult<Schema, History>>, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema>,
        SubjectResult<Schema, History>:
            WorthQueryApplicationProjection<Schema, SubjectQuery<Schema, History>>,
    {
        let WorthQueryAdmittedApplicationHistoryCapture {
            history,
            mut plan,
            metadata,
            limits,
        } = capture;
        let name = plan.query.name();
        let execution =
            execution_request_for(phase, &self.runtime.product_runtime).map_err(|_| {
                denial(
                    WorthQueryApplicationOneShotDenialKind::ForeignPlan,
                    name,
                    name,
                )
            })?;
        validate_one_shot_plan(&execution, self, &plan)?;
        refresh_governed_authorization(&execution, self, &mut plan).map_err(Denial::from)?;
        let ((raw, lineages), authorization, proof) = execute_authorized_read_with_access(
            &execution,
            self,
            &plan,
            |runtime, layout, security, plan| {
                metadata.validate(&execution, self, runtime, security, plan)?;
                if plan.root_window.is_some() {
                    return Err(Denial::SubjectMismatch);
                }
                admit_entity_resolution(
                    history.target(),
                    plan.query.read_graph(),
                    &plan.governance,
                    purpose,
                )?;
                let mut raw = read_bounded_root_rows(runtime, &execution, layout, plan, None)
                    .map_err(WorthQueryAuthorizedApplicationReadDenial::Read)?;
                if raw.raw.has_more {
                    return Err(Denial::CaptureLimitExceeded);
                }
                let lineages = resolve(
                    runtime,
                    &execution,
                    &plan.basis.relational_observation(),
                    &raw.raw.rows,
                    name,
                    limits,
                )?;
                if SubjectResult::<Schema, History>::NAME_REQUIREMENT.reads_names() {
                    observe_persistent_names(
                        runtime,
                        &execution,
                        plan,
                        &mut raw,
                        SubjectResult::<Schema, History>::NAME_REQUIREMENT.reads_groups(),
                    );
                }
                Ok((raw, lineages))
            },
        )?;
        let rows =
            finalize_one_shot(&execution, self, plan, raw, authorization, proof)?.into_rows();
        if rows.len() != lineages.len() {
            return Err(Denial::SubjectMismatch);
        }
        Ok(WorthQueryEntityLineageRead {
            subjects: lineages.into_iter().zip(rows).collect(),
        })
    }
}

fn admit_entity_resolution(
    target: &ApplicationHistoryTarget,
    contract: &WorthQueryInstalledGraphReadContract,
    governance: &WorthQueryApplicationQueryGovernance,
    purpose: WorthQueryEntityLineagePurpose,
) -> Result<(), Denial> {
    if !matches!(target, ApplicationHistoryTarget::Entity { entity } if entity == contract.root_entity())
    {
        return Err(Denial::SubjectMismatch);
    }
    if matches!(purpose, WorthQueryEntityLineagePurpose::Preview) {
        // Comparing projections must not turn omitted fields or relationship
        // effects into observable change information.
        if !contract.relations().is_empty()
            || !contract.predicates().is_empty()
            || !contract.related_predicates().is_empty()
            || contract.where_filter().is_some()
            || contract
                .root_paths()
                .iter()
                .any(|path| !path.guards().is_empty())
            || !contract.projections().iter().all(|field| {
                governance.is_disclosed(&field.slot_key_identity())
                    && governance
                        .admit_internal_projection(
                            (field.entity(), field.aspect(), field.field()),
                            field.field_key(),
                            ApplicationQueryObservableInfluence::Preview,
                        )
                        .is_some()
            })
        {
            return Err(Denial::MetadataDisclosureRefused);
        }
    }
    Ok(())
}

fn resolve(
    runtime: &RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    observation: &RelationalBranchObservation,
    rows: &WorthQueryApplicationDisclosedProjectionTree,
    query: &str,
    limits: WorthQueryApplicationHistoryCaptureLimits,
) -> Result<Vec<WorthQueryEntityLineage>, Denial> {
    if rows.iter().len() > limits.maximum_subjects.get() {
        return Err(Denial::CaptureLimitExceeded);
    }
    let mut resolved = BTreeMap::new();
    let mut visible = BTreeSet::new();
    let mut visits = 0usize;
    let mut retained_bytes = 0usize;
    for row in rows.iter() {
        let entity = row.entity_id();
        if resolved.contains_key(&entity) {
            continue;
        }
        let resolution = runtime
            .record_history_at_observation(execution, observation, entity)
            .map_err(|cause| match cause {
                RelationalObservationReadDenial::ForeignObservation => Denial::SubjectMismatch,
                RelationalObservationReadDenial::Execution(cause) => {
                    Denial::from(WorthQueryAuthorizedApplicationReadDenial::Read(
                        relational_read_denial(cause, query),
                    ))
                }
            })?
            .ok_or(Denial::SubjectMismatch)?;
        visits = visits
            .saturating_add(1)
            .saturating_add(resolution.metrics.event_visit_count)
            .saturating_add(resolution.metrics.reachable_commit_node_visits)
            .saturating_add(resolution.metrics.reachable_commit_catalog_probes)
            .saturating_add(resolution.metrics.reachable_commit_parent_edge_visits)
            .saturating_add(resolution.metrics.reachable_event_index_probe_count)
            .saturating_add(resolution.metrics.lineage_seed_index_probe_count);
        if visits > limits.maximum_source_visits.get() {
            return Err(Denial::CaptureLimitExceeded);
        }
        retained_bytes = retained_bytes
            .saturating_add(size_of::<WorthQueryEntityLineage>())
            .saturating_add(
                resolution
                    .resolved
                    .len()
                    .saturating_mul(size_of::<LineageId>()),
            );
        if retained_bytes > limits.maximum_owned_bytes.get() {
            return Err(Denial::StorageLimitExceeded);
        }
        visible.insert(resolution.start);
        resolved.insert(entity, (resolution.start, resolution.resolved));
    }
    Ok(rows
        .iter()
        .map(|row| {
            let entity = row.entity_id();
            let (lineage, successors) = &resolved[&entity];
            WorthQueryEntityLineage {
                entity,
                lineage: *lineage,
                resolved: successors
                    .iter()
                    .filter(|id| visible.contains(id))
                    .copied()
                    .collect(),
            }
        })
        .collect())
}
