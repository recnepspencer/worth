//! Native paired reads for facts whose owner compares an exact physical coordinate.
use super::{
    image::FactReadImage,
    relation_field::RelationFieldRevision,
    source_currentness::{comparison::workflow::observe_adjacency, Comparison, Stop},
    WorthQueryApplicationAdjacencyDirection as Direction,
    WorthQueryApplicationObservedFact as Fact,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectFieldLocator, AspectKey, LocatorAuthority};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial as Denial;
use worth_relational::facade::{
    identity::{EntityId, KindId},
    runtime::{
        RelationalAdjacencyDirection, RelationalAdjacencySupportDenial as EdgeStop,
        RelationalAppliedCandidateReadIdentity,
        RelationalFieldSupportComparisonDenial as FieldStop, RelationalPinnedRead,
        RelationalRuntime, VisibilityProjectionView,
    },
    snapshots::SnapshotHandle,
    transactions::RelationalExecutionDenialCause,
};

type Candidate = RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>;

impl Fact {
    pub fn support_equal_after_own_effect(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        before: &SnapshotHandle,
        after_own: &Candidate,
        complete: &Candidate,
    ) -> Result<bool, Denial> {
        execution
            .consult()
            .map_err(|cause| physical(cause.into()))?;
        let pair = CoupledImages {
            runtime,
            before,
            after_own,
            complete,
        };
        self.compare_observation(&pair.image(complete), execution, Comparison::Coupled(&pair))
            .map_err(|stop| match stop {
                Stop::Observation(cause) => source_stop(cause),
                Stop::Support(cause) => cause,
            })
    }
}

pub(super) struct CoupledImages<'a> {
    runtime: &'a RelationalRuntime,
    before: &'a SnapshotHandle,
    pub(super) after_own: &'a Candidate,
    pub(super) complete: &'a Candidate,
}

impl CoupledImages<'_> {
    fn image<'a>(&'a self, pin: &'a Candidate) -> FactReadImage<'a> {
        FactReadImage {
            runtime: self.runtime,
            before: self.before,
            applied: Some(pin),
        }
    }

    fn compare_anchor(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        anchor: EntityId,
        read: impl FnOnce(VisibilityProjectionView, VisibilityProjectionView) -> Result<bool, Denial>,
    ) -> Result<bool, Denial> {
        let a = self.after_own.project_candidate();
        let b = self.complete.project_candidate();
        let left = a
            .read_entity_retirement(execution, anchor)
            .map_err(physical)?;
        let right = b
            .read_entity_retirement(execution, anchor)
            .map_err(physical)?;
        match (left, right) {
            (None, None) => read(a, b),
            (Some(left), Some(right)) => Ok(left.kind_id() == right.kind_id()
                && left.created_at_version() == right.created_at_version()
                && left.deleted_at_version() == right.deleted_at_version()),
            _ => Ok(false),
        }
    }

    pub(super) fn entity(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        entity: EntityId,
    ) -> Result<bool, Denial> {
        self.compare_anchor(execution, entity, |_, _| {
            Ok(self
                .image(self.after_own)
                .live_kind(execution, entity)
                .map_err(physical)?
                == self
                    .image(self.complete)
                    .live_kind(execution, entity)
                    .map_err(physical)?)
        })
    }

    pub(super) fn field(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        entity: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<bool, Denial> {
        self.compare_anchor(execution, entity, |a, b| {
            let locus = AspectFieldLocator::new(
                LocatorAuthority::Authoritative,
                locator.aspect().aspect_key().clone(),
                locator.field_path().clone(),
            );
            a.compare_entity_field_support(execution, &b, entity, &locus)
                .map_err(field_stop)
        })
    }

    pub(super) fn aspect(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        entity: EntityId,
        aspect: &AspectKey,
    ) -> Result<bool, Denial> {
        self.compare_anchor(execution, entity, |a, b| {
            a.compare_entity_aspect_support(execution, &b, entity, aspect)
                .map_err(field_stop)
        })
    }

    pub(super) fn relation(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        kind: KindId,
        from: EntityId,
        to: EntityId,
    ) -> Result<bool, Denial> {
        self.compare_anchor(execution, from, |_, _| {
            Ok(self
                .image(self.after_own)
                .relations(execution, kind, from, to)?
                == self
                    .image(self.complete)
                    .relations(execution, kind, from, to)?)
        })
    }

    pub(super) fn relation_field(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        field: &RelationFieldRevision,
    ) -> Result<bool, Denial> {
        field
            .support_equal_between(
                execution,
                &self.after_own.project_candidate(),
                &self.complete.project_candidate(),
            )
            .map_err(physical)
    }

    pub(super) fn adjacency(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        kind: KindId,
        anchor: EntityId,
        direction: Direction,
        limit: usize,
        live_workflow: bool,
    ) -> Result<bool, Denial> {
        self.compare_anchor(execution, anchor, |_, _| {
            let left = self.image(self.after_own);
            let right = self.image(self.complete);
            if live_workflow {
                let read = |image| {
                    observe_adjacency(image, execution, kind, anchor, direction, limit)
                        .map_err(source_stop)
                };
                return Ok(read(&left)? == read(&right)?);
            }
            Ok(left.adjacency(execution, kind, anchor, direction, limit)?
                == right.adjacency(execution, kind, anchor, direction, limit)?)
        })
    }

    pub(super) fn source_adjacency(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        kind: KindId,
        anchor: EntityId,
        direction: RelationalAdjacencyDirection,
    ) -> Result<bool, Denial> {
        self.compare_anchor(execution, anchor, |a, b| {
            a.compare_live_source_adjacency_support(execution, &b, anchor, kind, direction)
                .map_err(|cause| match cause {
                    EdgeStop::Execution(cause) => physical(cause),
                    EdgeStop::Allocation(cause) => {
                        Denial::allocation_denied("coupled adjacency support", cause)
                    }
                    _ => unavailable(),
                })
        })
    }

    pub(super) fn recorded_equal(
        &self,
        fact: &Fact,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<bool, Denial> {
        Ok(fact.remains_equal_in_image(
            self.runtime,
            execution,
            self.before,
            Some(self.after_own),
        )? && fact.remains_equal_in_image(
            self.runtime,
            execution,
            self.before,
            Some(self.complete),
        )?)
    }
}

fn physical(cause: RelationalExecutionDenialCause) -> Denial {
    Denial::relational_read_stopped(cause, "coupled decision support")
}

pub(super) fn unavailable() -> Denial {
    Denial::new(Kind::MissingAuthoritativeFact, "coupled decision support")
}
fn field_stop(cause: FieldStop) -> Denial {
    match cause {
        FieldStop::Execution(cause) => {
            Denial::relational_read_stopped(cause, "coupled field support")
        }
        _ => Denial::new(
            Kind::MissingAuthoritativeFact,
            format!("coupled field support: {cause:?}"),
        ),
    }
}
pub fn source_stop(cause: super::WorthQuerySourceCurrentnessFailure) -> Denial {
    comparison_stop(cause, "coupled structural support")
}

pub(super) fn comparison_stop(
    cause: super::WorthQuerySourceCurrentnessFailure,
    subject: &'static str,
) -> Denial {
    use super::WorthQuerySourceCurrentnessFailure as Stop;
    match cause {
        Stop::Execution(cause) => Denial::relational_read_stopped(cause, subject),
        Stop::WorkBudgetExceeded => Denial::new(Kind::DecisionFactBudgetExceeded, subject),
        Stop::OutputObservation(cause) => Denial::output_observation(cause),
        Stop::ManagedIndex(cause) => Denial::managed_index(cause, subject),
        Stop::Unavailable => Denial::new(Kind::MissingAuthoritativeFact, subject),
    }
}
