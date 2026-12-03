//! An earlier occurrence can leave the wave once its retirement is applied.
use super::*;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationAttemptDenial as AttemptDenial,
    WorthQueryOutputDemandDenial as DemandDenial, WorthQueryOutputDemandDenialKind as DemandKind,
};
use worth_relational::facade::{
    mvcc::{RelationalRequiredOutputPublication, RequiredOutputRolePosture},
    runtime::{ProjectionAspectScope, RelationalEntityRetirement, VisibilityProjectionView},
    transactions::RelationalExecutionDenialCause,
};

/// Exact Native deletion, or a previously admitted generation that existed only
/// in this envelope and is now absent after retraction.
#[derive(Clone, Copy)]
pub(super) enum RetiredOccurrence {
    Deleted(RelationalEntityRetirement),
    Retracted(EntityId),
}

impl RetiredOccurrence {
    pub(super) fn source(self) -> EntityId {
        match self {
            Self::Deleted(retirement) => retirement.entity_id(),
            Self::Retracted(source) => source,
        }
    }
}

impl<S: ApplicationSchema> SynchronousOutputWave<S> {
    /// Only previously selected occurrences reach this check. A child writer
    /// already appended to the candidate must still settle its own effects.
    pub(super) fn retire_occurrence(
        &mut self,
        context: &SynchronousOutputAssembly<'_, '_, '_, '_, S>,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        row: usize,
    ) -> Result<bool, SynchronousOutputFailure> {
        let row = self.canonical(row);
        let task = &self.tasks[row];
        if let Some(retirement) = task.retired {
            self.require_retirement(context, candidate, task.subject, retirement)?;
            return Ok(true);
        }
        let Some(key) = task.key.as_ref() else {
            return Ok(false);
        };
        if !matches!(task.state, TaskState::Identified) {
            return Ok(false);
        }
        let pin = candidate
            .pin_source(context.execution)
            .map_err(CoupledSourceReadStop::from)?;
        let view = pin.project_candidate();
        let stop = |cause| read_stopped(task.subject, cause);
        let deleted = view
            .read_entity_retirement(context.execution, key.scope)
            .map_err(stop)?;
        let previous = task
            .settling
            .as_ref()
            .and_then(|settling| settling.previous.as_ref());
        let retirement = if let Some(previous) = previous {
            let (Some(deletion), Some(read)) = (deleted, previous.read()) else {
                return Ok(false);
            };
            let Some(publication) = context
                .owner
                .retained_parent_publication(context.execution, read)?
            else {
                return Ok(false);
            };
            if !retired_members(context.execution, task.subject, &view, key, &publication)? {
                return Ok(false);
            }
            RetiredOccurrence::Deleted(deletion)
        } else {
            let absent = |view: &VisibilityProjectionView| {
                entity_absent(view, context.execution, key.scope).map_err(stop)
            };
            if (deleted.is_none() && !absent(&view)?) || !absent(&context.before.project_read())? {
                return Ok(false);
            }
            deleted.map_or(
                RetiredOccurrence::Retracted(key.scope),
                RetiredOccurrence::Deleted,
            )
        };
        if candidate
            .prepared_route_index(context.execution, key.family, key.scope, &key.partition)
            .map_err(CoupledSourceReadStop::from)?
            .is_some()
        {
            return Ok(false);
        }
        self.tasks[row].retired = Some(retirement);
        Ok(true)
    }

    pub(super) fn prepare_occurrence(
        &self,
        context: &SynchronousOutputAssembly<'_, '_, '_, '_, S>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
        row: usize,
        inputs: Option<PreparedCoupledInputs>,
    ) -> Result<PlannedOutput, SynchronousOutputFailure> {
        let task = &self.tasks[row];
        if let Some(retirement) = task.retired {
            self.require_retirement(context, candidate, task.subject, retirement)?;
            return Ok(PlannedOutput::Prepared(None));
        }
        task.tree
            .prepare(context, candidate, inputs, task.component)
    }

    pub(super) fn require_retirement(
        &self,
        context: &SynchronousOutputAssembly<'_, '_, '_, '_, S>,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        subject: &'static str,
        retirement: RetiredOccurrence,
    ) -> Result<(), SynchronousOutputFailure> {
        let current = candidate
            .pin_source(context.execution)
            .map_err(CoupledSourceReadStop::from)?;
        let view = current.project_candidate();
        let still_retired = match retirement {
            RetiredOccurrence::Deleted(deletion) => view
                .read_entity_retirement(context.execution, deletion.entity_id())
                .map(|current| current == Some(deletion)),
            RetiredOccurrence::Retracted(source) => entity_absent(&view, context.execution, source),
        }
        .map_err(|cause| read_stopped(subject, cause))?;
        if still_retired {
            return Ok(());
        }
        Err(CoupledSourceReadStop::from(DemandDenial::new(
            DemandKind::SupersededSelectionDropped {
                source: retirement.source(),
            },
            subject,
        ))
        .into())
    }
}

fn retired_members(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    subject: &'static str,
    view: &VisibilityProjectionView,
    key: &super::super::occurrences::OccurrenceKey,
    publication: &RelationalRequiredOutputPublication,
) -> Result<bool, SynchronousOutputFailure> {
    let meaning = publication.meaning();
    if meaning.family != key.family
        || meaning.source_scope != key.scope
        || meaning.source_partition.bytes() != &key.partition
    {
        return Ok(false);
    }
    for (_, _, posture, member) in publication.members() {
        checkpoint(execution, subject, 1)?;
        if posture != RequiredOutputRolePosture::Retire
            && view
                .read_entity_retirement(execution, member)
                .map_err(|cause| read_stopped(subject, cause))?
                .is_none()
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn entity_absent(
    view: &VisibilityProjectionView,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    entity: EntityId,
) -> Result<bool, RelationalExecutionDenialCause> {
    view.entity_record_with_projection_scope(
        execution,
        entity,
        ProjectionAspectScope::empty(),
        |_| Some(()),
    )
    .map(|entity| entity.is_none())
}

fn read_stopped(
    subject: &'static str,
    cause: RelationalExecutionDenialCause,
) -> SynchronousOutputFailure {
    CoupledSourceReadStop::capture(AttemptDenial::relational_read_stopped(cause, subject)).into()
}
