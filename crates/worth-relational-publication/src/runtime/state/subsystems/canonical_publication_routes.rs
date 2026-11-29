use worth_relational_contracts::internal_port::execution::monotonic_time::RelationalCutoverDeadline;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard};
use worth_relational_contracts::internal_port as contracts;

use contracts::history::data::coordinates::CommitId;
use contracts::identity::data::primitives::VersionId;
use contracts::publication::patch::data::patch_position::PatchStreamPosition;
use dashmap::DashMap;
use worth_relational_branch::internal_port::branch::reference_publication_cell::RelationalBranchPublicationCell;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelope;
use worth_relational_branch::internal_port::history::data::positioned_canonical_commit::PositionedCanonicalCommit;

#[path = "canonical_publication_routes/associated_effect_observation.rs"]
pub mod associated_effect_observation;
#[path = "canonical_publication_routes/authored_writes.rs"]
pub mod authored_writes;
#[path = "canonical_publication_routes/branch_transition_stream.rs"]
pub mod branch_transition_stream;
#[path = "canonical_publication_routes/checkpoint_admission.rs"]
pub mod checkpoint_admission;
#[path = "canonical_publication_routes/fork_frontiers.rs"]
pub mod fork_frontiers;
#[path = "canonical_publication_routes/lifecycle_order_control.rs"]
pub mod lifecycle_order_control;
#[path = "canonical_publication_routes/patch_position_reservation.rs"]
pub mod patch_position_reservation;
#[path = "canonical_publication_routes/pending_settlement.rs"]
pub mod pending_settlement;
#[path = "canonical_publication_routes/performed_stream.rs"]
pub mod performed_stream;
pub(crate) use worth_relational_branch::internal_port::runtime::state::subsystems::history::canonical_publication_routes::position_admission;
#[path = "canonical_publication_routes/recovered_source.rs"]
pub mod recovered_source;
pub(crate) use authored_writes::commit_denial as authored_write_commit_denial;
pub(crate) use worth_relational_branch::internal_port::history::access::relevant_writes::generation::AuthoredWriteGeneration;
#[path = "canonical_publication_routes/indexed_catalog.rs"]
pub mod indexed_catalog;
#[path = "canonical_publication_routes/source_retirement.rs"]
pub mod source_retirement;
pub(crate) use branch_transition_stream::BranchTransitionPublication;
use branch_transition_stream::BranchTransitionStream;
pub use contracts::publication::patch::data::position_denial::RelationalCanonicalPositionAdmissionDenial;
pub(crate) use patch_position_reservation::PatchPositionReservationAdmission;
pub use patch_position_reservation::RelationalPatchPositionReservationCounters;
pub(crate) use performed_stream::PerformedCheckpointSelection;
use performed_stream::PerformedPublicationStream;
pub(crate) use source_retirement::RelationalPerformedSourceWalk;

pub struct RelationalCanonicalPublicationRoutes {
    pub(crate) touch_listeners: crate::publication::touch_window::CommitTouchListeners,
    checkpoint_catalog: RwLock<Arc<indexed_catalog::IndexedPublicationCatalog>>,
    by_commit: DashMap<CommitId, Arc<CanonicalPublicationRoute>>,
    by_version: DashMap<VersionId, Arc<CanonicalPublicationRoute>>,
    performed_stream: PerformedPublicationStream,
    pending_settlement: pending_settlement::PendingSettlementRoutes,
    settlement_route_visits: AtomicU64,
    branch_transitions: Arc<BranchTransitionStream>,
    lifecycle: RwLock<()>,
    lifecycle_order: std::sync::OnceLock<lifecycle_order_control::LifecycleOrderControl>,
}

impl std::fmt::Debug for RelationalCanonicalPublicationRoutes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RelationalCanonicalPublicationRoutes")
            .field("reserved_commit_count", &self.by_commit.len())
            .field("reserved_version_count", &self.by_version.len())
            .finish_non_exhaustive()
    }
}

struct CanonicalPublicationRoute {
    envelope: Arc<worth_relational_branch::internal_port::history::commit::envelope_residency::RelationalCommitEnvelopeResidency>,
    commit: contracts::history::data::commit_receipt::RelationalCommitReceipt,
    roots: contracts::branch::target::RelationalBranchRootDescriptor,
    handoff: Mutex<Option<CanonicalPublicationHandoff>>,
    performed_position: AtomicU64,
    performed: AtomicBool,
    settled: AtomicBool,
}

struct CanonicalPublicationHandoff {
    root: Arc<worth_relational_branch::internal_port::branch::root::RelationalBranchRoot>,
    publication_cell: Option<RelationalBranchPublicationCell>,
}

pub enum CanonicalPublicationRecordError {
    /// A memory-only publisher met a held reservation; nothing moved.
    ReservationContended,
    /// A durable publisher's request stopped while it waited for the
    /// reservation; it was assigned nothing.
    ReservationWaitStopped(worth_execution::WorkCeilingDenial),
    PositionCapacityExhausted,
    MemoryFrame(worth_relational_durability::internal_port::durability::canonical_commit_artifact::memory_publication::denial::MemoryFramePreparationDenial),
    /// A caller narrowed the memory cutover and its deadline elapsed before
    /// canonical assignment. No position or owner effect was produced.
    CutoverDeadlineElapsed,
    /// A caller's reversible cutoff stopped before canonical assignment.
    CallerCutoffStopped,
    /// The durable step did not make the positioned commit durable, so the
    /// position was not consumed and nothing was installed.
    Durable(worth_relational_storage::internal_port::durability::medium::step_stop::RelationalDurableStepStop),
}

pub struct PreparedCanonicalPublicationRoute {
    routes: Arc<RelationalCanonicalPublicationRoutes>,
    route: Arc<CanonicalPublicationRoute>,
    original_payload:
        worth_relational_durability::internal_port::durability::canonical_commit_artifact::prepared_payload::PreparedOriginalCanonicalPayload,
}

impl Default for RelationalCanonicalPublicationRoutes {
    fn default() -> Self {
        Self {
            touch_listeners: Default::default(),
            checkpoint_catalog: Default::default(),
            by_commit: DashMap::new(),
            by_version: DashMap::new(),
            performed_stream: PerformedPublicationStream::default(),
            pending_settlement: Default::default(),
            settlement_route_visits: AtomicU64::new(0),
            branch_transitions: Arc::default(),
            lifecycle: RwLock::new(()),
            lifecycle_order: Default::default(),
        }
    }
}

impl RelationalCanonicalPublicationRoutes {
    pub(crate) fn index_definition_frontier(&self) -> u64 {
        self.performed_stream.index_definition_frontier()
    }
    pub(crate) fn advance_position_floor(&self, floor: PatchStreamPosition) {
        self.performed_stream.advance_position_floor(floor);
    }

    pub(crate) fn install_recovered(
        &self,
        positioned: Arc<PositionedCanonicalCommit>,
        envelope: Arc<worth_relational_branch::internal_port::history::commit::envelope_residency::RelationalCommitEnvelopeResidency>,
        roots: contracts::branch::target::RelationalBranchRootDescriptor,
    ) -> Result<(), &'static str> {
        let (positioned, route) = recovered_source::prepare_route(positioned, envelope, roots)?;
        let installs_version_route = positioned.envelope().authority_kind().advances_version();
        if self
            .by_commit
            .insert(positioned.envelope().commit.commit_id, Arc::clone(&route))
            .is_some()
        {
            return Err("recovered canonical commit route is duplicated");
        }
        if installs_version_route
            && self
                .by_version
                .insert(positioned.envelope().commit.version_id, Arc::clone(&route))
                .is_some()
        {
            self.by_commit
                .remove(&positioned.envelope().commit.commit_id);
            return Err("recovered canonical version route is duplicated");
        }
        let position = positioned.position();
        self.performed_stream
            .link_recovered(positioned, Arc::clone(&route))?;
        route.set_position(position);
        Ok(())
    }

    pub(crate) fn reserve(
        routes: &Arc<Self>,
        envelope: Arc<worth_relational_branch::internal_port::history::commit::envelope_residency::RelationalCommitEnvelopeResidency>,
        root: Arc<worth_relational_branch::internal_port::branch::root::RelationalBranchRoot>,
        authored_writes: Option<AuthoredWriteGeneration>,
        original_payload: worth_relational_durability::internal_port::durability::canonical_commit_artifact::prepared_payload::PreparedOriginalCanonicalPayload,
    ) -> Result<PreparedCanonicalPublicationRoute, &'static str> {
        let resident = envelope.get().ok_or("prepared envelope is not resident")?;
        if !Arc::ptr_eq(&resident, original_payload.envelope()) {
            return Err("prepared payload differs from its original envelope owner");
        }
        let commit = resident.commit.clone();
        let roots = root
            .descriptor()
            .cloned()
            .ok_or("prepared root has no committed descriptor")?;
        envelope.replace_authored_write_generation(authored_writes);
        let route = Arc::new(CanonicalPublicationRoute {
            envelope,
            commit,
            roots,
            handoff: Mutex::new(Some(CanonicalPublicationHandoff {
                root,
                publication_cell: None,
            })),
            performed_position: AtomicU64::new(0),
            performed: AtomicBool::new(false),
            settled: AtomicBool::new(false),
        });
        let commit_id = route.commit.commit_id;
        let version_id = route.commit.version_id;
        if routes
            .by_commit
            .insert(commit_id, Arc::clone(&route))
            .is_some()
        {
            return Err("canonical publication commit identity is already reserved");
        }
        if routes
            .by_version
            .insert(version_id, Arc::clone(&route))
            .is_some()
        {
            routes.by_commit.remove(&commit_id);
            return Err("canonical publication version identity is already reserved");
        }
        routes.pending_settlement.register(Arc::clone(&route));
        Ok(PreparedCanonicalPublicationRoute {
            routes: Arc::clone(routes),
            route,
            original_payload,
        })
    }

    pub(crate) fn reservation_counters(&self) -> RelationalPatchPositionReservationCounters {
        self.performed_stream.reservation_counters()
    }

    pub(crate) fn pending_count(&self) -> usize {
        self.by_commit
            .iter()
            .filter(|route| !route.is_performed())
            .count()
    }

    pub(crate) fn remove_for_test(&self, commit_id: CommitId) -> bool {
        let Some((_, route)) = self.by_commit.remove(&commit_id) else {
            return false;
        };
        self.by_version.remove(&route.commit.version_id);
        self.pending_settlement.withdraw(&route);
        true
    }

    fn remove_unperformed(&self, route: &Arc<CanonicalPublicationRoute>) {
        if route.is_performed() {
            return;
        }
        self.by_commit
            .remove_if(&route.commit.commit_id, |_, existing| {
                Arc::ptr_eq(existing, route)
            });
        self.by_version
            .remove_if(&route.commit.version_id, |_, existing| {
                Arc::ptr_eq(existing, route)
            });
        self.pending_settlement.withdraw(route);
    }
}

impl PreparedCanonicalPublicationRoute {
    /// Owner-issued commit identity of the candidate this route publishes.
    /// Settlement is keyed by it before movement, so it must be readable
    /// without waiting for the route to perform.
    pub fn envelope_residency(
        &self,
    ) -> Arc<worth_relational_branch::internal_port::history::commit::envelope_residency::RelationalCommitEnvelopeResidency>{
        Arc::clone(&self.route.envelope)
    }

    pub fn commit_id(&self) -> CommitId {
        self.route.commit.commit_id
    }

    pub fn selected_position(&self, commit_id: CommitId) -> Option<PatchStreamPosition> {
        self.routes.stream_position(commit_id)
    }

    pub fn enter_publication(&self) -> RwLockReadGuard<'_, ()> {
        self.routes
            .lifecycle
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn record_performed_with_cutover<T>(
        &self,
        publication_cell: RelationalBranchPublicationCell,
        admission: PatchPositionReservationAdmission<'_, '_, '_>,
        cutover_before: Option<RelationalCutoverDeadline<'_>>,
        allow_effect: Option<&mut dyn FnMut() -> bool>,
        medium: Option<&worth_relational_durability::internal_port::durability::published_medium::binding::RelationalDurableMediumBinding>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        cutover: impl FnOnce(
            contracts::publication::patch::data::patch_position::PatchStreamPosition,
        ) -> T,
    ) -> Result<(Arc<PositionedCanonicalCommit>, T), CanonicalPublicationRecordError> {
        self.route
            .handoff
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_mut()
            .expect(/* Proof: Prepared route construction installs one handoff; this consuming movement is its only extraction and disarms Drop afterwards. */ "prepared route retains its handoff until movement")
            .publication_cell = Some(publication_cell);
        self.routes.performed_stream.record_with_cutover(
            Arc::clone(&self.route),
            &self.original_payload,
            admission,
            cutover_before,
            allow_effect,
            medium,
            execution,
            cutover,
        )
    }
}

impl Drop for PreparedCanonicalPublicationRoute {
    fn drop(&mut self) {
        if !self.route.is_performed() {
            self.routes.remove_unperformed(&self.route);
        }
    }
}

impl CanonicalPublicationRoute {
    pub(super) fn set_position(&self, position: PatchStreamPosition) {
        self.performed_position.store(position.0, Ordering::Release);
    }

    fn position(&self) -> Option<PatchStreamPosition> {
        match self.performed_position.load(Ordering::Acquire) {
            0 => None,
            value => Some(PatchStreamPosition(value)),
        }
    }

    pub(super) fn is_performed(&self) -> bool {
        self.performed.load(Ordering::Acquire)
    }

    pub(super) fn mark_performed(&self) {
        self.performed.store(true, Ordering::Release);
        self.handoff
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
    }

    pub(super) fn is_settled(&self) -> bool {
        self.settled.load(Ordering::Acquire)
    }

    pub(super) fn mark_settled(&self) {
        self.envelope.settle();
        self.settled.store(true, Ordering::Release);
    }

    pub(super) fn is_visible(&self) -> bool {
        if self.is_performed() {
            return true;
        }
        let handoff = self
            .handoff
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .and_then(|handoff| {
                handoff
                    .publication_cell
                    .as_ref()
                    .map(|cell| (cell.clone(), Arc::clone(&handoff.root)))
            });
        let handoff_visible =
            handoff.is_some_and(|(cell, root)| cell.currently_selects_root(&root));
        handoff_visible || self.is_performed()
    }
}

fn visible_envelope(
    route: Option<Arc<CanonicalPublicationRoute>>,
) -> Option<Arc<CanonicalCommitEnvelope>> {
    route.and_then(|route| route.is_visible().then(|| route.envelope.get()).flatten())
}

impl RelationalCanonicalPublicationRoutes {
    #[doc(hidden)]
    pub fn hold_transition_reservation_for_test<R>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        run: impl FnOnce() -> R,
    ) -> Result<R, worth_execution::WorkCeilingDenial> {
        let (_held, _) = self.performed_stream.hold_reservation_within(execution)?;
        Ok(run())
    }

    #[doc(hidden)]
    pub fn waiting_publisher_count_for_test(&self) -> usize {
        self.performed_stream.waiting_publisher_count_for_test()
    }
}
