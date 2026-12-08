//! The existing journal tail/codec algorithm, outside short admission locks.
use super::successor::JournalSuccessor;
use super::{operation::*, outcome::*, recovery::*, *};
use std::sync::{Arc, Mutex, Weak};
use worth_proof::LinearResource;

use worth_store_physical_format::MAXIMUM_RECORD_ANCHORS;

/// One original input waiting for the Home journal writer, including its original
/// cancellation lineage and input charge. Contention does not dispose it.
pub struct OrderedJournalPublicationAdmission {
    runtime: crate::physical_runtime::RuntimeIdentity,
    journal: OrderedJournalName,
    publication: Option<OrderedJournalPublication>,
    interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
}
pub enum OrderedJournalPublicationAdmissionProgress {
    Pending(OrderedJournalPublicationAdmission),
    Started(OrderedJournalPublicationStart),
}
impl OrderedJournalPublicationAdmission {
    pub fn advance(
        mut self,
        journal: &OrderedJournal<'_>,
    ) -> OrderedJournalPublicationAdmissionProgress {
        use OrderedJournalPublicationAdmissionProgress::{Pending, Started};
        if self.runtime != journal.runtime.runtime_identity() || self.journal != journal.name {
            return Started(OrderedJournalPublicationStart::Refused(
                OrderedJournalOperationFailure::ForeignReceiver,
            ));
        }
        match journal.admit_owned(&mut self.publication, &mut self.interruption) {
            Ok(start) => Started(start),
            Err(OrderedJournalOperationFailure::Busy) => Pending(self),
            Err(cause) => Started(OrderedJournalPublicationStart::Refused(cause)),
        }
    }
}
pub(in crate::physical_runtime) struct AdmissionReservation {
    pub(super) owner: Arc<Mutex<OrderedJournalState>>,
}
impl Drop for AdmissionReservation {
    fn drop(&mut self) {
        let done = {
            let mut state = self.owner.lock().unwrap_or_else(|p| p.into_inner());
            state.admitting = false;
            Arc::clone(&state.admitting_done)
        };
        done.notify_all();
    }
}
impl OrderedJournal<'_> {
    /// Retain the original before contended admission. Advancing this carrier
    /// never reconstructs its payload, deadline, charge, or interruption view.
    pub fn prepare_publication(
        &self,
        publication: OrderedJournalPublication,
        interruption: worth_execution::ExecutionInterruptionView,
    ) -> OrderedJournalPublicationAdmission {
        OrderedJournalPublicationAdmission {
            runtime: self.runtime.runtime_identity(),
            journal: self.name,
            publication: Some(publication),
            interruption: Some(Arc::new(interruption)),
        }
    }
    /// Reads the protected head and encodes one successor. I/O, hashing,
    /// allocation and short locks are cooperative, not hard real-time.
    pub fn start_publication(
        &self,
        publication: OrderedJournalPublication,
        interruption: worth_execution::ExecutionInterruptionView,
    ) -> OrderedJournalPublicationStart {
        self.start_owned(publication, Some(Arc::new(interruption)))
    }
    pub(super) fn start_owned(
        &self,
        publication: OrderedJournalPublication,
        mut interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> OrderedJournalPublicationStart {
        match self.admit_owned(&mut Some(publication), &mut interruption) {
            Ok(start) => start,
            Err(cause) => OrderedJournalPublicationStart::Refused(cause),
        }
    }
    /// A synchronous original that serializes with the Home journal writer: it
    /// waits behind the active original for at most its own deadline. Admission
    /// takes nothing from it before it succeeds, so a writer still busy at that
    /// deadline refuses exactly as `start_owned` does.
    pub(super) fn start_owned_after_writer(
        &self,
        publication: OrderedJournalPublication,
        interruption: Option<worth_execution::ExecutionInterruptionView>,
    ) -> OrderedJournalPublicationStart {
        let patience =
            std::time::Duration::from_millis(publication.deadline.signal_deadline().get());
        let clock = self.runtime.monotonic_clock();
        let deadline = clock.now() + patience;
        let (mut publication, mut interruption) = (Some(publication), interruption.map(Arc::new));
        loop {
            match self.admit_owned(&mut publication, &mut interruption) {
                Ok(start) => return start,
                Err(OrderedJournalOperationFailure::Busy) if clock.now() < deadline => {
                    let until = if interruption.is_some() {
                        deadline.min(clock.now() + std::time::Duration::from_millis(20))
                    } else {
                        deadline
                    };
                    self.await_active_writer(until);
                }
                Err(cause) => return OrderedJournalPublicationStart::Refused(cause),
            }
        }
    }
    pub(super) fn await_active_writer(&self, deadline: std::time::Instant) {
        self.runtime.await_journal_writer(deadline);
    }
    fn admit_owned(
        &self,
        publication: &mut Option<OrderedJournalPublication>,
        interruption: &mut Option<Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<OrderedJournalPublicationStart, OrderedJournalOperationFailure> {
        let _operation = self.runtime.enter_serving_operation().map_err(|denial| {
            Failure::Idempotency(
                crate::physical_runtime::PhysicalMutationIdempotencyIssuanceDenial::Shutdown(
                    denial,
                ),
            )
        })?;
        if let Some(stop) = interruption.as_ref().and_then(|v| v.check_live().err()) {
            return Err(OrderedJournalOperationFailure::OriginalRequestStopped(stop));
        }
        let owner = self.runtime.ordered_journal_owner();
        {
            let mut state = owner.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(position) = state.unresolved_first(self.name) {
                return Err(Failure::Unresolved { position }.into());
            }
            let active = state
                .active
                .as_ref()
                .and_then(Weak::upgrade)
                .is_some_and(|active| active.state().live);
            if state.admitting || active {
                return Err(OrderedJournalOperationFailure::Busy);
            }
            state.admitting = true;
        }
        let _reservation = AdmissionReservation {
            owner: owner.clone(),
        };
        // Entries staged before this original precede it in WAL order; when
        // they were not published, neither is it.
        if self.runtime.staged_journal_entries() > 0 {
            if !self
                .runtime
                .flush_staged_held(&_reservation, interruption.clone())
            {
                return Err(Failure::StagedPredecessor.into());
            }
            if let Some(position) = self
                .runtime
                .ordered_journal_state()
                .unresolved_first(self.name)
            {
                return Err(Failure::Unresolved { position }.into());
            }
        }
        let mut publication = publication
            .take()
            .ok_or(OrderedJournalOperationFailure::Stopped)?;
        let interruption = interruption.take();
        if publication.payload.is_empty() {
            return Err(Failure::EmptyPayload.into());
        }
        let digest: [u8; 32] = Sha256::digest(&publication.payload).into();
        let source = OrderedJournalPublicationSource {
            runtime: self.runtime.runtime_identity(),
            journal: self.name,
            position: publication.position,
            digest,
            bytes: publication.payload.len() as u64,
        };
        let planned =
            self.plan_successor(publication.position, &publication.payload, digest, None)?;
        let (record, expected_generation) = match planned.successor {
            JournalSuccessor::AlreadyCommitted(entry) => {
                return Ok(OrderedJournalPublicationStart::AlreadyCommitted(
                    OrderedJournalCommitted {
                        terminal: Arc::new(OrderedJournalPublicationTerminal {
                            source,
                            mutation: None,
                            outcome: None,
                            published: Some(OrderedJournalPublished::AlreadyCommitted(entry)),
                            failure: None,
                        }),
                    },
                ))
            }
            JournalSuccessor::Next {
                record,
                expected_generation,
                ..
            } => (record, expected_generation),
        };
        if expected_generation == 0 && planned.selected_anchors == MAXIMUM_RECORD_ANCHORS {
            return Err(Failure::AnchorTableFull.into());
        }
        let plan = AnchoredRecordAppend::single(
            record,
            self.name.anchor(),
            expected_generation,
            Arc::from(Vec::new()),
            material(self.name, publication.position, digest),
            publication.placement,
            publication.deadline,
        );
        let shared = Arc::new(JournalPublicationShared {
            source,
            owner: Arc::downgrade(&owner),
            state: Mutex::new(JournalProgress {
                plan: Some(plan),
                input: publication.input_memory.take(),
                interruption,
                preparing: false,
                stopped: false,
                live: true,
                recovery_alive: true,
                endpoint_live: true,
                returned: None,
                mutation: None,
                attempt: Weak::new(),
                existing: None,
                refusal: None,
                unresolved_duplicate: false,
                fact: None,
                settling: false,
                terminal: None,
                visibility: JournalTerminalVisibility::AwaitingBasePublication,
            }),
        });
        owner.lock().unwrap_or_else(|p| p.into_inner()).active = Some(Arc::downgrade(&shared));
        let custody = LinearResource::mint(source, &OrderedJournalPublicationAuthority::witness());
        Ok(OrderedJournalPublicationStart::Ready {
            operation: OrderedJournalPublicationOperation {
                shared: shared.clone(),
                custody: Some(custody),
            },
            recovery: OrderedJournalPublicationRecovery { shared },
        })
    }
}

impl ServingPhysicalRuntime {
    /// Sleeps until the Home journal writer is released or `deadline`. The
    /// active original's physical attempt publishes its own visibility; a
    /// writer holding admission notifies `admitting_done` on release.
    pub(super) fn await_journal_writer(&self, deadline: std::time::Instant) {
        let owner = self.ordered_journal_owner();
        let state = owner.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(active) = state.active.as_ref().and_then(Weak::upgrade)
            && active.state().live
        {
            drop(state);
            active.wait_until(self.monotonic_clock(), deadline);
            return;
        }
        if state.admitting {
            let now = self.monotonic_clock().now();
            if let Some(remaining) = deadline.checked_duration_since(now) {
                let done = Arc::clone(&state.admitting_done);
                let _ = done
                    .wait_timeout_while(state, remaining, |s| s.admitting)
                    .unwrap_or_else(|p| p.into_inner());
            }
            return;
        }
        drop(state);
        std::thread::yield_now();
    }
}

struct WriterWaitGuard<'a> {
    owner: &'a Arc<Mutex<OrderedJournalState>>,
}

impl Drop for WriterWaitGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.owner.lock().unwrap_or_else(|p| p.into_inner());
        state.writer_waiters = state.writer_waiters.saturating_sub(1);
    }
}

/// Takes the Home journal writer, waiting while another original holds it
/// until `deadline`. Refuses before taking it when any of `journals` holds an
/// indeterminate entry.
pub(super) fn admit_home_writer(
    runtime: &ServingPhysicalRuntime,
    journals: &[OrderedJournalName],
    deadline: PhysicalMutationDeadline,
    interruption: Option<&worth_execution::ExecutionInterruptionView>,
) -> Result<AdmissionReservation, OrderedJournalBundleFailure> {
    let clock = runtime.monotonic_clock();
    let until = clock.now() + std::time::Duration::from_millis(deadline.signal_deadline().get());
    let owner = runtime.ordered_journal_owner();
    loop {
        if let Some(stop) = interruption.and_then(|view| view.check_live().err()) {
            return Err(OrderedJournalBundleFailure::OriginalRequestStopped(stop));
        }
        let _waiting = {
            let mut state = owner.lock().unwrap_or_else(|p| p.into_inner());
            runtime.check_serving_admission().map_err(bundle_shutdown)?;
            if let Some((journal, position)) = journals
                .iter()
                .find_map(|name| state.unresolved_first(*name).map(|p| (*name, p)))
            {
                return Err(OrderedJournalBundleFailure::Journal {
                    journal,
                    failure: Failure::Unresolved { position },
                });
            }
            let active = state
                .active
                .as_ref()
                .and_then(Weak::upgrade)
                .is_some_and(|active| active.state().live);
            if !state.admitting && !active {
                state.admitting = true;
                return Ok(AdmissionReservation {
                    owner: owner.clone(),
                });
            }
            state.writer_waiters = state.writer_waiters.saturating_add(1);
            WriterWaitGuard { owner: &owner }
        };
        if clock.now() >= until {
            return Err(OrderedJournalBundleFailure::WriterBusy);
        }
        // Both writer release and an active original's visibility can wake the
        // wait. The short tick also bounds observation of shutdown.
        runtime.await_journal_writer(until.min(clock.now() + std::time::Duration::from_millis(20)));
    }
}

pub(super) fn bundle_shutdown(
    denial: crate::physical_runtime::ShutdownFenceDenial,
) -> OrderedJournalBundleFailure {
    OrderedJournalBundleFailure::Idempotency(
        crate::physical_runtime::PhysicalMutationIdempotencyIssuanceDenial::Shutdown(denial),
    )
}
