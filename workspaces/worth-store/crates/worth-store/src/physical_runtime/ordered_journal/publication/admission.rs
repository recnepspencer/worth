//! The existing journal tail/codec algorithm, outside short admission locks.
use super::{operation::*, outcome::*, recovery::*, *};
use std::sync::{Arc, Mutex, Weak};
use worth_proof::LinearResource;
use worth_store_physical_format::{RecordAnchor, MAXIMUM_RECORD_ANCHORS};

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
struct AdmissionReservation {
    owner: Arc<Mutex<OrderedJournalState>>,
}
impl Drop for AdmissionReservation {
    fn drop(&mut self) {
        self.owner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .admitting = false;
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
        let clock = worth_execution::MonotonicClock::system();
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
    /// The active original's physical attempt publishes its own visibility; a
    /// writer that has not bound one yet is inside its short admission.
    fn await_active_writer(&self, deadline: std::time::Instant) {
        let active = self
            .runtime
            .ordered_journal_owner()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .active
            .as_ref()
            .and_then(Weak::upgrade);
        if let Some(active) = active
            && active.state().live
        {
            active.wait_until(deadline);
        }
        std::thread::yield_now();
    }
    fn admit_owned(
        &self,
        publication: &mut Option<OrderedJournalPublication>,
        interruption: &mut Option<Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<OrderedJournalPublicationStart, OrderedJournalOperationFailure> {
        if let Some(stop) = interruption.as_ref().and_then(|v| v.check_live().err()) {
            return Err(OrderedJournalOperationFailure::OriginalRequestStopped(stop));
        }
        let owner = self.runtime.ordered_journal_owner();
        {
            let mut state = owner.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(position) = state.unresolved.get(&self.name) {
                return Err(Failure::Unresolved {
                    position: *position,
                }
                .into());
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
        let reader = self.reader().map_err(Failure::Read)?;
        let head = self.head_anchor(&reader);
        let head_position = head.map_or(0, RecordAnchor::generation);
        if publication.position >= 1 && publication.position <= head_position {
            let entry = self
                .locate(&reader, publication.position)
                .map_err(Failure::Read)?;
            return if entry.payload_sha256() == digest {
                Ok(OrderedJournalPublicationStart::AlreadyCommitted(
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
            } else {
                Err(Failure::PositionConflict(entry).into())
            };
        }
        if Some(publication.position) != head_position.checked_add(1) {
            return Err(Failure::PositionGap {
                head: head_position,
                requested: publication.position,
            }
            .into());
        }
        let anchor_table_full =
            reader.selected_record_anchors().iter().count() == MAXIMUM_RECORD_ANCHORS;
        if head.is_none() && anchor_table_full {
            return Err(Failure::AnchorTableFull.into());
        }
        let head_header = match head {
            Some(anchor) => Some((
                read_header(&reader, self, anchor.record()).map_err(Failure::Read)?,
                anchor.record(),
            )),
            None => None,
        };
        drop(reader);
        let header = JournalRecordHeader::successor(
            self.name,
            head_header
                .as_ref()
                .map(|(header, record)| (header, *record)),
            &publication.payload,
        )
        .filter(|header| header.position == publication.position)
        .ok_or(Failure::Read(OrderedJournalReadFailure::Damaged))?;

        let plan = AnchoredRecordAppend {
            record: header.encode_record(&publication.payload),
            anchor: self.name.anchor(),
            expected_generation: head_position,
            idempotency: material(self.name, publication.position, digest),
            placement: publication.placement,
            deadline: publication.deadline,
            released: Arc::from(Vec::new()),
        };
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
