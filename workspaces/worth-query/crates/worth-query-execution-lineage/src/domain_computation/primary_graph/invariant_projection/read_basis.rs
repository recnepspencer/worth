//! An operation reads one genuine Native phase. Applied rows do not borrow a
//! mutable runtime or acquire the graph owner's lock during Native preparation.
use super::*;
use worth_relational::facade::identity::KindId;
pub mod footprint;
pub mod kept_answers;
pub(in crate::domain_computation::primary_graph) mod reading_epochs;
pub mod selection;
pub use footprint::{CapturedReadFootprint, ReadFootprintRecorder};
pub use kept_answers::{KeptAnswer, KeptAnswers};
pub use selection::ProjectionEntitySelection;
use worth_relational::facade::{
    runtime::{
        RelationalAppliedCandidateReadIdentity, RelationalAppliedCandidateReadQualification,
        RelationalPinnedRead, RelationalRuntime, VisibilityProjectionView,
    },
    snapshots::SnapshotHandle,
};

pub enum NativeProjectionRead<'a> {
    /// The recorder is present only where the caller wants the read's
    /// dependencies. Reaching the runtime itself leaves them untracked.
    Committed(&'a RelationalRuntime, Option<&'a ReadFootprintRecorder>),
    Applied {
        before: &'a RelationalPinnedRead,
        candidate: &'a RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        /// The committed runtime the caller already holds on loan, if any.
        /// Only the candidate's committed basis is ever read from it.
        basis_runtime: Option<&'a RelationalRuntime>,
    },
}

pub struct ProjectionResolvedEntity {
    pub entity: EntityId,
    pub kind: KindId,
    pub phase: Option<RelationalAppliedCandidateReadQualification>,
}

impl<'r> NativeProjectionRead<'r> {
    pub fn origin<'a>(
        &self,
        snapshot: &'a SnapshotHandle,
    ) -> super::super::projection_read_origin::ProjectionReadOriginRef<'a> {
        match self {
            Self::Committed(..) => {
                super::super::projection_read_origin::ProjectionReadOriginRef::Committed(snapshot)
            }
            Self::Applied { candidate, .. } => {
                super::super::projection_read_origin::ProjectionReadOriginRef::Applied(
                    candidate.candidate_identity().qualification(),
                )
            }
        }
    }
    pub fn candidate_identity(&self) -> Option<&RelationalAppliedCandidateReadIdentity> {
        match self {
            Self::Committed(..) => None,
            Self::Applied { candidate, .. } => Some(candidate.candidate_identity()),
        }
    }
    pub fn runtime_instance_id(&self) -> u64 {
        match self {
            Self::Committed(runtime, _) => runtime.runtime_instance_id(),
            Self::Applied { candidate, .. } => candidate
                .candidate_identity()
                .proposal()
                .runtime_instance_id(),
        }
    }
    pub const fn version(&self, snapshot: &SnapshotHandle) -> VersionId {
        match self {
            Self::Committed(..) => snapshot.version_id(),
            Self::Applied { candidate, .. } => candidate
                .candidate_identity()
                .proposal()
                .proposed_version_id(),
        }
    }
    /// The applied candidate this read borrows, for the read's whole life.
    pub fn applied_pin_lent(
        &self,
    ) -> Option<&'r RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>> {
        match self {
            Self::Applied { candidate, .. } => Some(candidate),
            Self::Committed(..) => None,
        }
    }
    pub fn applied_pin(
        &self,
    ) -> Option<&RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>> {
        match self {
            Self::Applied { candidate, .. } => Some(candidate),
            Self::Committed(..) => None,
        }
    }
    pub fn coupled_chain_overlay(
        &self,
    ) -> Option<&'r worth_relational::facade::mvcc::RelationalCoupledChainOverlay> {
        self.applied_pin_lent()?.coupled_chain_overlay()
    }
    /// The committed runtime this read borrows, for the read's whole life:
    /// a nested committed read lends it without holding the reader.
    pub fn committed_runtime_lent(&self) -> Option<&'r RelationalRuntime> {
        self.untracked();
        match self {
            Self::Committed(runtime, _) => Some(runtime),
            Self::Applied { .. } => None,
        }
    }
    pub fn committed_runtime(&self) -> Option<&RelationalRuntime> {
        self.untracked();
        match self {
            Self::Committed(runtime, _) => Some(runtime),
            Self::Applied { .. } => None,
        }
    }
    /// Observe one scoped index entry without lending the untracked runtime.
    pub(super) fn incoming_aggregate(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
        index: worth_relational::facade::indexes::DerivedIndexId,
        relation: KindId,
        target: EntityId,
    ) -> Result<
        worth_relational::facade::indexes::IncomingRelationAggregate,
        worth_relational::facade::indexes::IncomingRelationAggregateDenial,
    > {
        use worth_relational::facade::indexes::IncomingRelationAggregateDenial as Denial;
        let Self::Committed(runtime, recorder) = self else {
            return Err(Denial::IndexUnavailable);
        };
        let aggregate = runtime
            .index_access()
            .incoming_relation_aggregate(execution, snapshot, index, target)?;
        if let Some(recorder) = recorder {
            recorder.incoming_aggregate(relation, index, target);
        }
        Ok(aggregate)
    }

    /// The recorder of a read whose dependencies the caller wants.
    pub fn footprint(&self) -> Option<&'r ReadFootprintRecorder> {
        match self {
            Self::Committed(_, recorder) => *recorder,
            Self::Applied { .. } => None,
        }
    }
    /// This answer rests on more than recorded addresses.
    pub fn untracked(&self) {
        if let Some(recorder) = self.footprint() {
            recorder.untracked();
        }
    }
    pub fn pin(
        &self,
        snapshot: &SnapshotHandle,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        RelationalPinnedRead<()>,
        worth_relational::facade::runtime::RelationalPinnedReadAdmissionDenial,
    > {
        self.untracked();
        self.pin_recorded(snapshot, execution)
    }
    /// A pin whose caller records every dependency of what it reads.
    pub fn pin_recorded(
        &self,
        snapshot: &SnapshotHandle,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        RelationalPinnedRead<()>,
        worth_relational::facade::runtime::RelationalPinnedReadAdmissionDenial,
    > {
        match self {
            Self::Committed(runtime, _) => runtime
                .read_truth()
                .pin_read_capability(snapshot, &[], execution)
                .map(RelationalPinnedRead::into_projection_read),
            Self::Applied { candidate, .. } => Ok((*candidate).clone().into_projection_read()),
        }
    }
    pub fn projection(&self, snapshot: &SnapshotHandle) -> Option<VisibilityProjectionView> {
        self.untracked();
        self.projection_recorded(snapshot)
    }
    /// A view whose caller records every dependency of what it reads.
    pub fn projection_recorded(
        &self,
        snapshot: &SnapshotHandle,
    ) -> Option<VisibilityProjectionView> {
        match self {
            Self::Committed(runtime, _) => runtime.read_truth().project_snapshot(snapshot),
            Self::Applied { candidate, .. } => Some(candidate.project_candidate()),
        }
    }
    pub fn observe_field<Output>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
        entity: EntityId,
        kind: KindId,
        locator: &worth_foundational::facade::AspectFieldLocator,
        action: impl for<'raw> FnOnce(
            worth_relational::facade::runtime::RelationalProjectedFieldObservation<'raw>,
        ) -> Output,
    ) -> Result<
        Option<Output>,
        worth_relational::facade::transactions::RelationalExecutionDenialCause,
    > {
        let Some(view) = self.projection_recorded(snapshot) else {
            self.untracked();
            return Ok(None);
        };
        let recorder = self.footprint();
        if let Some(recorder) = recorder {
            recorder.field(entity, locator);
        }
        let action =
            |observed: worth_relational::facade::runtime::RelationalProjectedFieldObservation<
                '_,
            >| {
                if let (Some(recorder), None) = (recorder, observed.value()) {
                    recorder.aspect(entity, locator.aspect().aspect_key());
                }
                action(observed)
            };
        super::super::application_attempt::observe_field_from_view_admitted(
            &view, execution, entity, kind, locator, action,
        )
    }
    pub fn resolve_entity(
        &self,
        installed: &super::super::WorthQueryInstalledEntityResolutionContext,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
        entity: &str,
        aspect: &str,
        field: &str,
        expected: worth_foundational::facade::AspectValue,
    ) -> (
        Result<ProjectionResolvedEntity, super::super::WorthQueryEntityResolutionDenial>,
        usize,
    ) {
        match self {
            Self::Committed(runtime, recorder) => {
                let truth = match installed.at_snapshot(
                    runtime,
                    snapshot,
                    super::super::WorthQueryPrincipalResolutionMode::Ordinary,
                ) {
                    Ok(truth) => truth,
                    Err(cause) => return (Err(cause), 0),
                };
                if let Some(recorder) = recorder {
                    record_resolution(recorder, installed, (entity, aspect, field), &expected);
                }
                let (result, work) =
                    truth.resolve_with_work(execution, entity, aspect, field, expected);
                if let (Some(recorder), Ok(value)) = (recorder, &result) {
                    recorder.entity(value.entity_id());
                }
                (
                    result.map(|value| ProjectionResolvedEntity {
                        entity: value.entity_id(),
                        kind: value.entity_kind(),
                        phase: None,
                    }),
                    work,
                )
            }
            Self::Applied {
                before, candidate, ..
            } => {
                let (result, work) = installed.resolve_applied_with_work(
                    execution, before, candidate, entity, aspect, field, &expected,
                );
                (
                    result.map(|value| ProjectionResolvedEntity {
                        entity: value.entity,
                        kind: value.kind,
                        phase: Some(value.candidate),
                    }),
                    work,
                )
            }
        }
    }
}

/// Records the equality point a resolution probes, whether or not it answers.
fn record_resolution(
    recorder: &ReadFootprintRecorder,
    installed: &super::super::WorthQueryInstalledEntityResolutionContext,
    (entity, aspect, field): (&str, &str, &str),
    expected: &worth_foundational::facade::AspectValue,
) {
    let layout = installed.layout.equality_field(entity, aspect, field);
    match layout.and_then(|layout| layout.equality_index_id.map(|index| (layout, index))) {
        Some((layout, index)) => {
            recorder.index_point(index, layout.entity_kind, &layout.locator, expected);
        }
        None => recorder.untracked(),
    }
}

mod court_doors_for_test;
