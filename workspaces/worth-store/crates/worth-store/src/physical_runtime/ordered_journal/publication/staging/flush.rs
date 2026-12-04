//! Publishing staged entries: alone, ahead of another writer, or as the
//! prefix of a led publication's single WAL member.
use super::super::admission::{admit_home_writer, AdmissionReservation};
use super::super::bundle::plan::PlannedBundle;
use super::*;
use crate::physical_runtime::ordered_journal::frame::MAXIMUM_HEADER_BYTES;
use std::sync::Arc;
use worth_store_physical_format::MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES;

type Failure = OrderedJournalBundleFailure;
type Interruption = Option<Arc<worth_execution::ExecutionInterruptionView>>;
type Cell = Arc<Mutex<OrderedJournalStagedFate>>;

fn set(cell: &Cell, fate: OrderedJournalStagedFate) {
    *cell.lock().unwrap_or_else(|p| p.into_inner()) = fate;
}

fn failed_fate(failure: &Failure) -> OrderedJournalStagedFate {
    if failure.proven_no_effect() {
        OrderedJournalStagedFate::ProvenNoEffect
    } else {
        OrderedJournalStagedFate::Unresolved
    }
}

/// Entries, distinct journals and conservative framed bytes of a sequence.
fn shape<'a>(
    entries: impl Iterator<Item = (OrderedJournalName, &'a OrderedJournalPublication)>,
) -> (usize, usize, u64) {
    let mut journals = Vec::new();
    let (mut count, mut bytes) = (0, 0_u64);
    for (name, publication) in entries {
        count += 1;
        bytes =
            bytes.saturating_add(publication.payload.len() as u64 + MAXIMUM_HEADER_BYTES as u64);
        if !journals.contains(&name) {
            journals.push(name);
        }
    }
    (count, journals.len(), bytes)
}

impl ServingPhysicalRuntime {
    /// The most framed record bytes one ordered-journal WAL member carries:
    /// the record access policy's append limit, within the share of one WAL
    /// segment a record batch may fill.
    pub fn ordered_journal_batch_bytes(&self) -> u64 {
        let segment = self
            .durability_observation()
            .wal_policy()
            .segment_byte_limit()
            .get()
            .get();
        u64::from(self.record_access_policy().append_byte_limit().get()).min(
            segment
                / crate::physical_runtime::anchored_records::publication::WAL_SEGMENT_SHARE_DIVISOR,
        )
    }

    fn fits(&self, (entries, journals, bytes): (usize, usize, u64)) -> bool {
        entries <= MAXIMUM_BUNDLE_ENTRIES
            && journals <= MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES
            && bytes <= self.ordered_journal_batch_bytes()
    }

    /// Publishes every staged entry now, waiting out a busy writer for at
    /// most the staged entries' deadline. `true` once every entry staged
    /// before the call, including entries another writer is publishing, has
    /// left `Staged`.
    pub fn flush_staged_journal_entries(&self, interruption: Interruption) -> bool {
        let Some(deadline) = self.unsettled_stage_deadline() else {
            return true;
        };
        // Taking the writer outlasts any writer publishing taken entries; a
        // staged journal's indeterminate entry refuses only its own bundle.
        match admit_home_writer(self, &[], deadline, interruption.as_deref()) {
            Ok(writer) => {
                self.flush_staged_held(&writer, interruption);
                true
            }
            Err(_) => self.staged_journal_entries() == 0,
        }
    }

    /// Publishes the staged entries under the writer the caller holds, so
    /// they precede the caller's own publication in WAL order. `false` when
    /// any of them was not published.
    pub(in crate::physical_runtime::ordered_journal::publication) fn flush_staged_held(
        &self,
        writer: &AdmissionReservation,
        interruption: Interruption,
    ) -> bool {
        let (staged, _taken) = self.take_staged(writer);
        self.publish_staged(staged, interruption)
    }

    /// Publishes staged entries in order, as few bundles as their limits
    /// allow. After a failed bundle the rest were never submitted.
    fn publish_staged(&self, staged: Vec<StagedJournalEntry>, interruption: Interruption) -> bool {
        let mut rest = staged.into_iter().peekable();
        let mut stopped = false;
        while rest.peek().is_some() {
            if stopped {
                rest.for_each(|entry| set(&entry.cell, OrderedJournalStagedFate::ProvenNoEffect));
                return false;
            }
            let mut chunk: Vec<StagedJournalEntry> = Vec::new();
            while let Some(next) = rest.peek() {
                let grown = shape(
                    chunk
                        .iter()
                        .chain(std::iter::once(next))
                        .map(|entry| (entry.journal, &entry.publication)),
                );
                if !chunk.is_empty() && !self.fits(grown) {
                    break;
                }
                chunk.push(rest.next().expect("peeked entry"));
            }
            let mut bundle = self.ordered_journal_bundle();
            let mut cells = Vec::with_capacity(chunk.len());
            for entry in chunk {
                if bundle.stage(entry.journal, entry.publication).is_err() {
                    set(&entry.cell, OrderedJournalStagedFate::ProvenNoEffect);
                    stopped = true;
                    continue;
                }
                cells.push(entry.cell);
            }
            if stopped {
                cells
                    .iter()
                    .for_each(|cell| set(cell, OrderedJournalStagedFate::ProvenNoEffect));
                continue;
            }
            match bundle.publish_held(interruption.clone()) {
                Ok(published) => {
                    for (cell, (_, receipt)) in cells.iter().zip(published.entries()) {
                        set(cell, OrderedJournalStagedFate::Committed(receipt.entry()));
                    }
                }
                Err(failure) => {
                    let fate = failed_fate(&failure);
                    cells.iter().for_each(|cell| set(cell, fate));
                    stopped = true;
                }
            }
        }
        !stopped
    }

    /// Publishes `publication` as the next entry of `journal` behind every
    /// staged entry, with the entries this thread's follower supplies, as one
    /// WAL member when they fit one record batch. Otherwise the staged entries
    /// publish first and the lead follows; a follower whose entries no longer
    /// fit beside the lead is declined and its owner publishes them later.
    pub fn publish_led(
        &self,
        journal: OrderedJournalName,
        mut publication: OrderedJournalPublication,
        owner: (u64, [u8; 32]),
        interruption: Interruption,
    ) -> Result<OrderedJournalPublished, Failure> {
        let deadline = publication.deadline;
        let writer = admit_home_writer(self, &[journal], deadline, interruption.as_deref())?;
        let (payload_bytes, digest) = publication.payload_identity();
        let (staged, _taken) = self.take_staged(&writer);
        let follower = self.take_follower(journal);
        let lead = OrderedJournalLead {
            journal,
            position: publication.position,
            payload_sha256: digest,
            owner_identity: owner.0,
            owner_digest: owner.1,
        };
        let followers = match follower.as_ref().map(|follower| follower.follow(&lead)) {
            Some(Err(refusal)) => {
                self.restore_staged(staged);
                follower
                    .expect("refusing follower")
                    .settle(OrderedJournalFollowerFate::ProvenNoEffect);
                return Err(Failure::FollowerRefused {
                    detail: refusal.detail,
                });
            }
            Some(Ok(entries)) => self.position_followers(&staged, (journal, &publication), entries),
            None => Ok(Vec::new()),
        };
        let followers = match followers {
            Ok(followers) => followers,
            Err(read) => {
                self.restore_staged(staged);
                if let Some(follower) = &follower {
                    follower.settle(OrderedJournalFollowerFate::ProvenNoEffect);
                }
                return Err(Failure::Journal {
                    journal,
                    failure: OrderedJournalPublicationFailure::Read(read),
                });
            }
        };
        let settle_follower = |fate: OrderedJournalFollowerFate| {
            if let Some(follower) = &follower {
                follower.settle(fate);
            }
        };
        if payload_bytes.saturating_add(MAXIMUM_HEADER_BYTES as u64)
            > self.ordered_journal_batch_bytes()
            && let Err(failure) = crate::physical_runtime::ordered_journal::chunks::stage(
                self,
                journal,
                &mut publication,
                digest,
                interruption.clone(),
            )
        {
            self.restore_staged(staged);
            settle_follower(OrderedJournalFollowerFate::ProvenNoEffect);
            return Err(failure);
        }
        let combined = shape(
            staged
                .iter()
                .map(|entry| (entry.journal, &entry.publication))
                .chain(std::iter::once((journal, &publication)))
                .chain(followers.iter().map(|(name, follower)| (*name, follower))),
        );
        let mut tail = vec![(journal, publication)];
        tail.extend(followers);
        let tail = if self.fits(combined) {
            let cells: Vec<Cell> = staged.iter().map(|entry| entry.cell.clone()).collect();
            let entries = staged
                .into_iter()
                .map(|entry| (entry.journal, entry.publication))
                .chain(tail);
            match self.publish_planned(entries, &writer, interruption.clone()) {
                Ok(Ok(published)) => {
                    let (prefix, rest) = published.entries().split_at(cells.len());
                    for (cell, (_, receipt)) in cells.iter().zip(prefix) {
                        set(cell, OrderedJournalStagedFate::Committed(receipt.entry()));
                    }
                    return Ok(self.settle_tail(rest, journal, &settle_follower));
                }
                Ok(Err(failure)) => {
                    let fate = failed_fate(&failure);
                    cells.iter().for_each(|cell| set(cell, fate));
                    settle_follower(match fate {
                        OrderedJournalStagedFate::Unresolved => {
                            OrderedJournalFollowerFate::Unresolved
                        }
                        _ => OrderedJournalFollowerFate::ProvenNoEffect,
                    });
                    return Err(failure);
                }
                Err((returned, _)) => {
                    // Planning refused or the batch exceeds its byte limit:
                    // nothing was written; publish the staged prefix alone.
                    let mut returned = returned.into_iter();
                    let staged: Vec<_> = cells
                        .into_iter()
                        .map(|cell| {
                            let (journal, publication) = returned.next().expect("staged entry");
                            StagedJournalEntry {
                                journal,
                                publication,
                                cell,
                            }
                        })
                        .collect();
                    if !self.publish_staged(staged, interruption.clone()) {
                        settle_follower(OrderedJournalFollowerFate::ProvenNoEffect);
                        return Err(Failure::StagedPredecessor);
                    }
                    returned.collect::<Vec<_>>()
                }
            }
        } else {
            if !self.publish_staged(staged, interruption.clone()) {
                settle_follower(OrderedJournalFollowerFate::ProvenNoEffect);
                return Err(Failure::StagedPredecessor);
            }
            tail
        };
        self.publish_tail(tail, journal, &writer, interruption, &settle_follower)
    }

    /// The lead, with its followers when they fit one batch beside it. A
    /// follower that supplied no entries is settled with the lead's fate.
    fn publish_tail(
        &self,
        mut tail: Vec<(OrderedJournalName, OrderedJournalPublication)>,
        journal: OrderedJournalName,
        writer: &AdmissionReservation,
        interruption: Interruption,
        settle_follower: &dyn Fn(OrderedJournalFollowerFate),
    ) -> Result<OrderedJournalPublished, Failure> {
        let declined = tail.len() > 1 && !self.fits(shape(tail.iter().map(|(n, p)| (*n, p))));
        if declined {
            tail.truncate(1);
            settle_follower(OrderedJournalFollowerFate::Declined);
        }
        match self.publish_planned(tail, writer, interruption) {
            Ok(Ok(published)) if !declined => {
                Ok(self.settle_tail(published.entries(), journal, settle_follower))
            }
            Ok(Ok(published)) => Ok(published.entries()[0].1),
            Ok(Err(failure)) | Err((_, failure)) if !declined => {
                settle_follower(match failure.proven_no_effect() {
                    true => OrderedJournalFollowerFate::ProvenNoEffect,
                    false => OrderedJournalFollowerFate::Unresolved,
                });
                Err(failure)
            }
            Ok(Err(failure)) | Err((_, failure)) => Err(failure),
        }
    }

    /// Settles the follower, if any, from the receipts after the lead's; a
    /// follower that supplied no entries commits none.
    fn settle_tail(
        &self,
        tail: &[(OrderedJournalName, OrderedJournalPublished)],
        _journal: OrderedJournalName,
        settle_follower: &dyn Fn(OrderedJournalFollowerFate),
    ) -> OrderedJournalPublished {
        settle_follower(OrderedJournalFollowerFate::Committed(
            tail[1..]
                .iter()
                .map(|(name, receipt)| (*name, receipt.entry()))
                .collect(),
        ));
        tail[0].1
    }

    /// Plans `entries` as one bundle and appends it when its framed records
    /// fit one batch. `Err` returns the entries untouched: nothing happened.
    #[allow(clippy::type_complexity)]
    fn publish_planned(
        &self,
        entries: impl IntoIterator<Item = (OrderedJournalName, OrderedJournalPublication)>,
        _writer: &AdmissionReservation,
        interruption: Interruption,
    ) -> Result<
        Result<OrderedJournalBundlePublished, Failure>,
        (
            Vec<(OrderedJournalName, OrderedJournalPublication)>,
            Failure,
        ),
    > {
        let mut bundle = self.ordered_journal_bundle();
        let mut refused = None;
        for (name, publication) in entries {
            if refused.is_some() {
                bundle.entries.push((name, publication));
                continue;
            }
            // Staging validates order and limits; on refusal keep the entry.
            if let Err(denial) = bundle.check_stage(name, &publication) {
                refused = Some(Failure::Staging(denial));
            }
            bundle.entries.push((name, publication));
        }
        if let Some(failure) = refused.or_else(|| bundle.refuse_unresolved().err()) {
            return Err((bundle.into_entries(), failure));
        }
        let deadline = match bundle.deadline() {
            Ok(deadline) => deadline,
            Err(failure) => return Err((bundle.into_entries(), failure)),
        };
        match bundle.plan(deadline) {
            Ok(PlannedBundle::Durable(published)) => Ok(Ok(published)),
            Ok(PlannedBundle::Append(planned))
                if planned.record_bytes <= self.ordered_journal_batch_bytes() =>
            {
                Ok(bundle.execute_planned(
                    planned.append,
                    &planned.receipts,
                    planned.heads,
                    interruption,
                ))
            }
            Ok(PlannedBundle::Append(planned)) => {
                let failure = Failure::Batch(
                    crate::physical_runtime::RecordAppendDenial::BatchByteLimitExceeded {
                        required_bytes: planned.record_bytes,
                        maximum_bytes: self.ordered_journal_batch_bytes(),
                    },
                );
                Err((bundle.into_entries(), failure))
            }
            Err(failure) => Err((bundle.into_entries(), failure)),
        }
    }
}
