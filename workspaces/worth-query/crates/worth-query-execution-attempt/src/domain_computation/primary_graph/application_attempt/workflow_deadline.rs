//! A definition's total deadline bounds its instance's whole lineage on the
//! installed trusted clock. Preparation refuses a step once the deadline has
//! elapsed and commit uses that same admitted instant; cancellation stays
//! open, so an overdue instance can always end.

use crate::domain_computation::primary_graph::workflow::instance::WorkflowInstanceState;
use worth_foundational::facade::{AspectFieldLocator, AspectValue, CanonicalTimestamp};
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

use super::{
    observe_field_value, WorthQueryApplicationObservedFact, WorthQueryCompleteApplicationReadSet,
};
use crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout;
use crate::domain_computation::runtime_time::WorthQueryRuntimeTimeDenial;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

/// The total deadline, in milliseconds, the definition declares.
pub(super) fn definition_deadline(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    definition: EntityId,
    facts: &mut Vec<WorthQueryApplicationObservedFact>,
) -> Result<Option<u64>, WorthQueryApplicationAttemptDenial> {
    positive_field(
        execution,
        (runtime, snapshot),
        (definition, layout.definition.entity_kind),
        &layout.definition.total_deadline_milliseconds,
        facts,
        "workflow definition total deadline is malformed",
    )
}

/// The Unix-epoch millisecond the instance's lineage must finish by.
pub(super) fn instance_deadline(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    instance: EntityId,
    facts: &mut Vec<WorthQueryApplicationObservedFact>,
) -> Result<Option<u64>, WorthQueryApplicationAttemptDenial> {
    positive_field(
        execution,
        (runtime, snapshot),
        (instance, layout.instance.entity_kind),
        &layout.instance.deadline,
        facts,
        "workflow instance deadline is malformed",
    )
}

/// A single wall-clock sample for the workflow operation. Clock failure is
/// reported if and when the operation needs a lineage deadline.
pub struct WorkflowPreparationTime(Option<u64>);

impl WorkflowPreparationTime {
    pub fn from_admitted_at(
        admitted: Result<CanonicalTimestamp, WorthQueryRuntimeTimeDenial>,
    ) -> Self {
        Self(
            admitted
                .ok()
                .and_then(|at| u64::try_from(at.micros_since_unix_epoch).ok())
                .map(|micros| micros / 1_000),
        )
    }

    fn unix_milliseconds(&self) -> Result<u64, WorthQueryApplicationAttemptDenial> {
        self.0.ok_or_else(unavailable)
    }

    pub fn start_deadline(
        &self,
        inherited: Option<u64>,
        declared: Option<u64>,
    ) -> Result<Option<WorkflowDeadline>, WorthQueryApplicationAttemptDenial> {
        match (inherited, declared) {
            (None, None) => Ok(None),
            (inherited, declared) => {
                let admitted_at = self.unix_milliseconds()?;
                let own = declared.map(|duration| admitted_at.saturating_add(duration));
                let expires_at = inherited.into_iter().chain(own).min();
                Ok(expires_at.map(|expires_at| WorkflowDeadline {
                    admitted_at,
                    expires_at,
                }))
            }
        }
    }

    pub fn admit_deadline(
        &self,
        expires_at: u64,
    ) -> Result<WorkflowDeadline, WorthQueryApplicationAttemptDenial> {
        let deadline = WorkflowDeadline {
            admitted_at: self.unix_milliseconds()?,
            expires_at,
        };
        deadline.check()?;
        Ok(deadline)
    }
}

/// Deadline and the exact sampled instant used to admit the original step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkflowDeadline {
    admitted_at: u64,
    expires_at: u64,
}

impl WorkflowDeadline {
    pub fn expires_at(self) -> u64 {
        self.expires_at
    }

    pub fn check(self) -> Result<(), WorthQueryApplicationAttemptDenial> {
        if self.admitted_at < self.expires_at {
            Ok(())
        } else {
            Err(deadline_elapsed())
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum WorkflowDeadlineAdmission {
    Open,
    Elapsed,
    Latched,
}

impl<Schema, Operation, Input, Scope, Phase>
    WorthQueryCompleteApplicationReadSet<Schema, Operation, Input, Scope, Phase>
{
    pub(super) fn bind_workflow_deadline(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        time: &WorkflowPreparationTime,
        layout: &WorthQueryWorkflowLayout,
        instance: EntityId,
        live: bool,
    ) -> Result<WorkflowDeadlineAdmission, WorthQueryApplicationAttemptDenial> {
        let snapshot = self.lease.snapshot();
        let mut facts = Vec::new();
        let admission = self.lease.handle().with_runtime(execution, |runtime| {
            let state = observe_field_value(
                runtime, execution, snapshot, instance, layout.instance.entity_kind, &layout.instance.state,
            )?;
            if state == Some(AspectValue::UInt64(WorkflowInstanceState::DeadlineElapsed.persisted_tag())) {
                return Ok(WorkflowDeadlineAdmission::Latched);
            }
            if !live {
                return Ok(WorkflowDeadlineAdmission::Open);
            }
            if let Some(deadline) = instance_deadline(execution, runtime, snapshot, layout, instance, &mut facts)? {
                match time.admit_deadline(deadline) {
                    Ok(admitted) => self.workflow_deadline = Some(admitted),
                    Err(cause) if cause.kind() == WorthQueryApplicationAttemptDenialKind::WorkflowInstanceDeadlineElapsed =>
                        return Ok(WorkflowDeadlineAdmission::Elapsed),
                    Err(cause) => return Err(cause),
                }
            }
            Ok(WorkflowDeadlineAdmission::Open)
        })?;
        self.append_completed_facts(facts, execution.allocation_policy())?;
        Ok(admission)
    }
}

pub(super) fn deadline_elapsed() -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(
        WorthQueryApplicationAttemptDenialKind::WorkflowInstanceDeadlineElapsed,
        "workflow instance total deadline has elapsed",
    )
}

fn positive_field(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    (runtime, snapshot): (&RelationalRuntime, &SnapshotHandle),
    (entity_id, kind): (EntityId, KindId),
    locator: &AspectFieldLocator,
    facts: &mut Vec<WorthQueryApplicationObservedFact>,
    malformed: &'static str,
) -> Result<Option<u64>, WorthQueryApplicationAttemptDenial> {
    match observe_field_value(runtime, execution, snapshot, entity_id, kind, locator)? {
        None => {
            facts.push(WorthQueryApplicationObservedFact::AbsentField {
                entity_id,
                kind,
                locator: locator.clone(),
            });
            Ok(None)
        }
        Some(AspectValue::UInt64(value)) if value > 0 => {
            facts.push(WorthQueryApplicationObservedFact::Field {
                entity_id,
                kind,
                locator: locator.clone(),
                value: AspectValue::UInt64(value),
            });
            Ok(Some(value))
        }
        Some(_) => Err(WorthQueryApplicationAttemptDenial::new(
            WorthQueryApplicationAttemptDenialKind::InvalidAuthoritativeValue,
            malformed,
        )),
    }
}

fn unavailable() -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(
        WorthQueryApplicationAttemptDenialKind::WorkflowTrustedTimeUnavailable,
        "the installed clock cannot bound a workflow deadline",
    )
}
