//! Managed expectations retain owner-issued support, never an Execution loan.
use crate::domain_computation::primary_graph::access_strategy::realized_footprint::{
    CapturedManagedInfluence, CheckedRealizedSource,
};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_execution_contracts::facade::ManagedHistoryRelevanceDenial as HistoryDenial;
use worth_relational::facade::{
    history::{
        RelationalAuthoredManagedSourceImpact, RelationalAuthoredWriteDenial,
        RelationalAuthoredWriteOccurrence,
    },
    identity::EntityId,
    runtime::{ManagedIndexSourceObservation, RelationalRuntime},
    snapshots::SnapshotHandle,
    transactions::RelationalExecutionDenialCause,
};

/// Descriptive locator within the already checked schema/runtime/branch affinity.
/// The retained Native observation, not this key, supplies Source currentness.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ManagedSourceReadKey {
    pub obligation: [u8; 32],
    pub authorization: [u8; 32],
    pub scope: EntityId,
    pub influence: Option<ManagedInfluenceOrigin>,
    pub previous_output: bool,
    pub applied_prefix: bool,
}
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ManagedInfluenceOrigin {
    pub parameters: [u8; 32],
    pub audience: [u8; 32],
    pub content: worth_foundational::facade::ProjectedCandidateContentV1,
}

#[derive(Clone)]
pub struct ManagedSourceRead {
    key: ManagedSourceReadKey,
    authorization: Arc<super::SourceReadAuthorization>,
    native: Arc<ManagedIndexSourceObservation>,
    influence: Option<Arc<CapturedManagedInfluence>>,
    /// Candidate support of a read a coupled decision took from this
    /// committed observation; never part of the observation's identity.
    alignment: Option<Arc<super::AppliedSourceAlignment>>,
    candidate: Option<Arc<CandidateSource>>,
    _allocation: Arc<crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation>,
}
struct CandidateSource {
    publication:
        Arc<worth_query_execution_runtime::facade::provider_session::WorthQueryAppliedSourceRead>,
    positioned: std::sync::OnceLock<Arc<ManagedIndexSourceObservation>>,
}

pub struct CheckedManagedSource(CheckedSource);
enum CheckedSource {
    Whole(Arc<ManagedIndexSourceObservation>),
    Realized(CheckedRealizedSource),
}
impl CheckedManagedSource {
    pub fn is_realized(&self) -> bool {
        matches!(self.0, CheckedSource::Realized(_))
    }
    pub fn native(&self) -> &ManagedIndexSourceObservation {
        match &self.0 {
            CheckedSource::Whole(value) => value,
            CheckedSource::Realized(value) => value.native(),
        }
    }
}
impl ManagedSourceRead {
    pub fn new(
        obligation: [u8; 32],
        scope: EntityId,
        native: Arc<ManagedIndexSourceObservation>,
        allocation: Arc<
            crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation,
        >,
        influence: Option<Arc<CapturedManagedInfluence>>,
        parameters: [u8; 32],
        authorization: Arc<super::SourceReadAuthorization>,
    ) -> Self {
        Self {
            key: ManagedSourceReadKey {
                obligation,
                authorization: authorization.identity(),
                previous_output: false,
                applied_prefix: false,
                scope,
                influence: influence.as_ref().map(|capture| ManagedInfluenceOrigin {
                    parameters,
                    audience: capture.audience(),
                    content: capture.content(),
                }),
            },
            native,
            authorization,
            influence,
            alignment: None,
            candidate: None,
            _allocation: allocation,
        }
    }
    /// This observation as a coupled decision read it at an applied
    /// candidate Native proved aligned with it.
    pub fn with_applied_alignment(mut self, alignment: Arc<super::AppliedSourceAlignment>) -> Self {
        self.alignment = Some(alignment);
        self
    }
    /// The decision read the settled input basis even if its own output or
    /// another coupled member subsequently writes the indexed Source.
    pub fn for_previous_output(mut self) -> Self {
        self.key.previous_output = true;
        self
    }

    /// Read the maintained root prepared over this candidate, and retain
    /// custody to position that observation only after its own publication.
    pub fn with_applied_root(
        mut self,
        execution: &ExecutionRequest<'_, '_>,
        alignment: Arc<super::AppliedSourceAlignment>,
        publication: Arc<
            worth_query_execution_runtime::facade::provider_session::WorthQueryAppliedSourceRead,
        >,
    ) -> Result<Self, RelationalExecutionDenialCause> {
        self._allocation.claim_arc::<CandidateSource>(execution)?;
        self.key.applied_prefix = true;
        self.alignment = Some(alignment);
        self.candidate = Some(Arc::new(CandidateSource {
            publication,
            positioned: std::sync::OnceLock::new(),
        }));
        Ok(self)
    }

    pub fn applied_alignment(&self) -> Option<&Arc<super::AppliedSourceAlignment>> {
        self.alignment.as_ref()
    }
    pub fn authorization(&self) -> &Arc<super::SourceReadAuthorization> {
        &self.authorization
    }
    pub fn key(&self) -> &ManagedSourceReadKey {
        &self.key
    }
    pub fn native(&self) -> &ManagedIndexSourceObservation {
        &self.native
    }
    pub fn has_verified_realized_footprint(&self) -> bool {
        self.influence.is_some()
    }
    pub fn history_selector(
        &self,
        runtime: &RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        Option<worth_relational::facade::history::RelationalAuthoredManagedSourceSelector>,
        RelationalAuthoredWriteDenial,
    > {
        match &self.influence {
            Some(capture) => capture.history_selector(runtime, execution),
            None => Ok(None),
        }
    }
    pub fn history_impact(
        &self,
        runtime: &RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: &RelationalAuthoredWriteOccurrence,
    ) -> Result<RelationalAuthoredManagedSourceImpact, HistoryDenial> {
        self.history_capture()?
            .history_impact(runtime, execution, occurrence)
    }
    /// Caller must have released runtime/attempt gates before opaque acquisition.
    pub fn history_relevant(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        impact: RelationalAuthoredManagedSourceImpact,
    ) -> Result<bool, HistoryDenial> {
        self.history_capture()?.history_relevant(execution, impact)
    }
    fn history_capture(&self) -> Result<&CapturedManagedInfluence, HistoryDenial> {
        self.influence.as_deref().ok_or(HistoryDenial::Native(
            RelationalAuthoredWriteDenial::UnsupportedManagedSourceSelector,
        ))
    }
    pub fn same_truth<E: 'static>(
        &self,
        other: &Self,
        admit: &mut impl FnMut(u64) -> Result<(), E>,
        reserve: &mut impl FnMut(u64) -> Result<Option<worth_execution::ExecutionMemoryReservation>, E>,
        fault: &mut impl FnMut(
            worth_query_execution_contracts::facade::ProjectionContentComparisonFault,
        ) -> E,
        frames: &mut dyn FnMut(
            &worth_relational::facade::content::RelationalContentFrame,
            &worth_relational::facade::content::RelationalContentFrame,
        ) -> Result<bool, E>,
    ) -> Result<bool, E> {
        if self.key != other.key || !self.authorization.same_truth(&other.authorization, admit)? {
            return Ok(false);
        }
        Ok(match (&self.influence, &other.influence) {
            (None, None) => self.native.same_source(&other.native),
            (Some(left), Some(right)) if Arc::ptr_eq(left, right) => true,
            (Some(left), Some(right)) => {
                return left.same_inputs(right, admit, reserve, fault, frames);
            }
            _ => false,
        })
    }
    pub fn same_published_source<E: 'static>(
        &self,
        other: &Self,
        admit: &mut impl FnMut(u64) -> Result<(), E>,
    ) -> Result<bool, E> {
        // Full issued Source equality is stronger than realized influence
        // equality. The caller owns the candidate-to-publication transition;
        // this does not turn an uncommitted pin into a Source observation.
        Ok(self.key.obligation == other.key.obligation
            && self.key.scope == other.key.scope
            && self.authorization.same_truth(&other.authorization, admit)?
            && self.native.same_source(&other.native))
    }
    pub fn same_selected_membership<E: 'static>(
        &self,
        other: &Self,
        admit: &mut impl FnMut(u64) -> Result<(), E>,
    ) -> Result<bool, E> {
        if !self.authorization.same_truth(&other.authorization, admit)? {
            return Ok(false);
        }
        let (Some(left_origin), Some(right_origin), Some(left), Some(right)) = (
            self.key.influence,
            other.key.influence,
            &self.influence,
            &other.influence,
        ) else {
            return Ok(false);
        };
        if self.key.obligation != other.key.obligation
            || self.key.scope != other.key.scope
            || left_origin.parameters != right_origin.parameters
            || left_origin.audience != right_origin.audience
        {
            return Ok(false);
        }
        left.same_selected_membership(right, admit)
    }
    pub fn remains_equal(
        &self,
        runtime: &RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
    ) -> Result<bool, super::WorthQuerySourceCurrentnessFailure> {
        self.checked_at(runtime, execution, snapshot)
            .map(|checked| checked.is_some())
    }
    pub fn checked_at(
        &self,
        runtime: &RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
    ) -> Result<Option<CheckedManagedSource>, super::WorthQuerySourceCurrentnessFailure> {
        self.authorization
            .validate_current(runtime, execution, snapshot)
            .map_err(super::WorthQuerySourceCurrentnessFailure::OutputObservation)?;
        let native = match &self.candidate {
            Some(candidate) => match candidate.positioned.get() {
                Some(native) => native,
                None => return Ok(None),
            },
            None => &self.native,
        };
        if Self::whole_source_is_current(runtime, execution, snapshot, native)? {
            return Ok(Some(CheckedManagedSource(CheckedSource::Whole(
                Arc::clone(native),
            ))));
        }
        match &self.influence {
            Some(influence) => influence
                .revalidate(runtime, execution, snapshot)
                .map(|checked| {
                    checked.map(|value| CheckedManagedSource(CheckedSource::Realized(value)))
                }),
            None => Ok(None),
        }
    }
    pub(crate) fn position_applied_root(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
    ) -> Result<(), worth_relational::facade::runtime::ManagedIndexSourcePreparationDenial> {
        use worth_relational::facade::runtime::{
            DerivedRelationReadDenial, ManagedIndexSourcePreparationDenial as Stop,
        };
        let Some(candidate) = &self.candidate else {
            return Ok(());
        };
        if candidate.positioned.get().is_none() {
            let positioned = candidate
                .publication
                .observe_published(execution, runtime, snapshot)?;
            self._allocation
                .claim_arc::<ManagedIndexSourceObservation>(execution)
                .map_err(|cause| Stop::Source(DerivedRelationReadDenial::Request(cause)))?;
            let _ = candidate.positioned.set(Arc::new(positioned));
        }
        Ok(())
    }

    fn whole_source_is_current(
        runtime: &RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
        native: &ManagedIndexSourceObservation,
    ) -> Result<bool, super::WorthQuerySourceCurrentnessFailure> {
        use super::WorthQuerySourceCurrentnessFailure as Stop;
        runtime
            .read_truth()
            .managed_index_source_is_current(execution, snapshot, native)
            .map_err(|cause| match cause {
                worth_relational::facade::runtime::ManagedIndexSourcePreparationDenial::Source(
                    worth_relational::facade::runtime::DerivedRelationReadDenial::Request(cause),
                ) => Stop::Execution(cause),
                _ => Stop::Unavailable,
            })
    }
}
impl PartialEq for ManagedSourceRead {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.authorization == other.authorization
            && self.native.same_source(&other.native)
            && match (&self.influence, &other.influence) {
                (None, None) => true,
                (Some(left), Some(right)) => Arc::ptr_eq(left, right),
                _ => false,
            }
    }
}
impl Eq for ManagedSourceRead {}
impl std::fmt::Debug for ManagedSourceRead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ManagedSourceRead")
            .field("key", &self.key)
            .field("revision", &self.native.source_revision())
            .finish_non_exhaustive()
    }
}
