//! The leader/follower group-commit cohort queue.
//!
//! A committer encodes its frame into the [`UnflushedWalTail`] under the log
//! lock, then waits for the durability it asked for. If no leader is active
//! it becomes the leader: it takes a cohort from the tail, releases the lock,
//! writes the cohort and performs one sync for every waiter's strongest
//! demand. Followers that arrive meanwhile only append to the tail, so one
//! sync settles a whole cohort. A failed write or sync fuses the store's
//! [`Health`]: every waiter is refused and nothing is reported durable that
//! might not be.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use worth_id::{usize_to_u64, HomeId};

use crate::media::{sync_full, Health};
use crate::wal::frame::{ValidatedRecord, CHUNK_SCRATCH_BYTES, SEGMENT_HEADER_BYTES};
use crate::wal::policy::WalGroupCommitPolicy;
use crate::wal::segments::{create_segment, Segment};
use crate::wal::tail::{TailBatch, UnflushedWalTail};
use crate::{
    AchievedDurability, Error, Media, StorageBudgetEnvelope, StorageRequest, StorageUsage,
    SyncStrength,
};

/// How far a waiter needs its frame to have gone.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Need {
    Written,
    Ordered,
    Durable,
}

/// Where the open segment stands.
pub(crate) struct WalTip {
    pub(crate) ends: std::collections::VecDeque<u64>,
    /// The retained segments before the active one, ascending.
    pub(crate) sealed: Vec<Segment>,
    /// The segment frames are appended to.
    pub(crate) active: Segment,
    pub(crate) active_len: u64,
    pub(crate) last_lsn: u64,
}

struct WalState {
    ends: std::collections::VecDeque<u64>,
    loans: std::collections::BTreeMap<u64, usize>,
    hold: Option<hold::Hold>,
    next_lsn: u64,
    tail: UnflushedWalTail,
    written: u64,
    ordered: u64,
    durable: u64,
    leader: bool,
    demand: Need,
    sealed: Vec<Segment>,
    active: Segment,
    active_len: u64,
}

impl WalState {
    fn reached(&self, lsn: u64, need: Need) -> bool {
        match need {
            Need::Written => self.written >= lsn,
            Need::Ordered => self.ordered >= lsn,
            Need::Durable => self.durable >= lsn,
        }
    }

    /// Seals the active segment and makes `next` the active one.
    fn roll_to(&mut self, next: Segment) {
        let sealed = std::mem::replace(&mut self.active, next);
        self.sealed.push(sealed);
    }
}

/// What a leader's round changed, applied when it hands leadership back.
struct Round {
    active_len: u64,
    new_segments: Vec<Segment>,
    rolled_through: Option<u64>,
    synced: Option<AchievedDurability>,
}

/// The write-ahead log of one open store.
pub(crate) struct WalLog {
    media: Arc<dyn Media>,
    home: HomeId,
    epoch: u32,
    clustered: bool,
    policy: WalGroupCommitPolicy,
    segment_bytes: u64,
    envelope: StorageBudgetEnvelope,
    state: Mutex<WalState>,
    turn: Condvar,
    health: Health,
}

mod cursor;
mod hold;
pub(crate) use cursor::WalLoan;
mod leadership;
use leadership::Leadership;

/// The settings a log is opened with.
pub(crate) struct WalSettings {
    pub(crate) home: HomeId,
    pub(crate) epoch: u32,
    pub(crate) clustered: bool,
    pub(crate) policy: WalGroupCommitPolicy,
    pub(crate) segment_bytes: u64,
    pub(crate) envelope: StorageBudgetEnvelope,
}

impl WalLog {
    pub(crate) fn open(
        media: Arc<dyn Media>,
        health: Health,
        settings: WalSettings,
        tip: WalTip,
    ) -> Self {
        let state = WalState::from_tip(tip);
        Self {
            media,
            home: settings.home,
            epoch: settings.epoch,
            clustered: settings.clustered,
            policy: settings.policy,
            segment_bytes: settings.segment_bytes,
            envelope: settings.envelope,
            state: Mutex::new(state),
            turn: Condvar::new(),
            health,
        }
    }

    fn lock(&self) -> MutexGuard<'_, WalState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Assigns the next contiguous LSNs to `records` in the unflushed tail,
    /// moving each out. The one place a record enters the log. The flag
    /// reports a tail over its byte budget, which the caller must drive to
    /// at least `Written`.
    pub(crate) fn reserve(
        &self,
        records: &mut [ValidatedRecord<'_>],
        blobs: Vec<crate::PinnedBlobs>,
        class: crate::AdmissionClass,
    ) -> Result<(u64, bool), Error> {
        if records.iter().any(|p| p.is_cluster() != self.clustered) {
            return Err(Error::InvalidConfig {
                reason: "mixed WAL frame kinds",
            });
        }

        let mut state = self.lock();
        self.health.check()?;
        let first = state.next_lsn;
        let next = first
            .checked_add(usize_to_u64(records.len()))
            .ok_or(Error::Exhausted)?;
        let bytes = records
            .iter()
            .map(|record| usize_to_u64(record.wire_len()))
            .fold(0, u64::saturating_add);
        let usage = StorageUsage {
            wal_tail: usize_to_u64(state.tail.len_bytes()),
            ..StorageUsage::default()
        };
        let spill = !self.envelope.admits(&usage, StorageRequest::WalTail(bytes));
        if let Some(hold) = &mut state.hold {
            hold.reserve(first, records, self.segment_bytes, blobs, class)?;
        }
        for (lsn, record) in (first..next).zip(records) {
            state.tail.push(lsn, self.epoch, record.take());
        }
        state.next_lsn = next;
        Ok((next - 1, spill))
    }

    /// Drives every frame through `lsn` to `need`.
    /// Refuses an LSN this log never assigned (a commit of another log).
    pub(crate) fn drive(&self, lsn: u64, need: Need) -> Result<(), Error> {
        let mut state = self.lock();
        if lsn >= state.next_lsn {
            return Err(Error::ForeignCommit);
        }
        loop {
            self.health.check()?;
            if state.reached(lsn, need) {
                return Ok(());
            }
            if state.leader {
                state.demand = state.demand.max(need);
                state = self
                    .turn
                    .wait(state)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                continue;
            }
            let round_need = need.max(std::mem::replace(&mut state.demand, Need::Written));
            let batch = state.tail.take(
                self.policy.max_cohort_records(),
                self.policy.max_cohort_bytes(),
            );
            let active = state.active;
            let active_len = state.active_len;
            let leader = Leadership::take(self, state);
            let outcome = self.write_round(&batch, round_need, active, active_len);
            state = leader.finish();
            match outcome {
                Ok(round) => {
                    Self::apply(&mut state, &batch, round);
                    let keep =
                        usize::try_from(self.envelope.wal_tail_bytes()).unwrap_or(usize::MAX);
                    state.tail.recycle(batch, keep);
                }
                Err(error) => {
                    self.health.fuse(&error);
                    return Err(error);
                }
            }
        }
    }

    fn apply(state: &mut WalState, batch: &TailBatch, round: Round) {
        if let Some(last) = batch.last_lsn() {
            state.written = state.written.max(last);
        }
        if let Some(through) = round.rolled_through {
            state.ordered = state.ordered.max(through);
            state.durable = state.durable.max(through);
        }
        match round.synced {
            Some(AchievedDurability::PowerLoss) => {
                state.ordered = state.written;
                state.durable = state.written;
            }
            Some(AchievedDurability::Ordered) => state.ordered = state.written,
            None => {}
        }
        state.index_batch(batch, &round.new_segments);
        for segment in round.new_segments {
            state.roll_to(segment);
        }
        state.active_len = round.active_len;
    }

    /// Writes one cohort, rolling segments at the size limit, then syncs. A
    /// chunked record's whole wire length decides its roll, so all its
    /// frames land in one segment (a fresh one may hold a larger record).
    fn write_round(
        &self,
        batch: &TailBatch,
        need: Need,
        mut active: Segment,
        mut len: u64,
    ) -> Result<Round, Error> {
        let (mut run_start, mut run_end) = (0, 0);
        let mut new_segments = Vec::new();
        let mut rolled_through = None;
        let header_len = usize_to_u64(SEGMENT_HEADER_BYTES);
        for &(lsn, frame) in &batch.frames {
            let held = len.saturating_add(usize_to_u64(run_end - run_start));
            // Roll once the open segment holds frames (written, or pending in
            // this round) and the next frame would overflow it.
            if held > header_len && held.saturating_add(usize_to_u64(frame)) > self.segment_bytes {
                self.media
                    .append(&active.name(), batch.run(run_start..run_end)?)?;
                sync_full(self.media.as_ref(), &active.name())?;
                rolled_through = Some(lsn - 1);
                active = Segment {
                    index: active.index + 1,
                    first_lsn: lsn,
                };
                self.create_segment(active)?;
                new_segments.push(active);
                (len, run_start) = (header_len, run_end);
            }
            run_end = run_end.checked_add(frame).ok_or(Error::Exhausted)?;
        }
        if let Some(record) = &batch.chunked {
            let mut scratch = Vec::with_capacity(CHUNK_SCRATCH_BYTES);
            for index in 0..record.chunks() {
                record.encode_chunk(index, &mut scratch)?;
                self.media.append(&active.name(), &scratch)?;
            }
            len = len.saturating_add(usize_to_u64(record.wire_len()));
        } else if run_end > run_start {
            self.media
                .append(&active.name(), batch.run(run_start..run_end)?)?;
            len = len.saturating_add(usize_to_u64(run_end - run_start));
        }
        let synced = match need {
            Need::Written => None,
            Need::Ordered => Some(self.media.sync(&active.name(), SyncStrength::Barrier)?),
            Need::Durable => {
                sync_full(self.media.as_ref(), &active.name())?;
                Some(AchievedDurability::PowerLoss)
            }
        };
        Ok(Round {
            active_len: len,
            new_segments,
            rolled_through,
            synced,
        })
    }

    /// Creates a segment whose name is durable before any frame lands in it.
    pub(crate) fn create_segment(&self, segment: Segment) -> Result<(), Error> {
        create_segment(self.media.as_ref(), self.home, segment)
    }

    /// Makes every committed frame durable, then starts a fresh segment if
    /// the open one holds frames, so a later checkpoint can retire it.
    pub(crate) fn seal(&self) -> Result<u64, Error> {
        let last = self.last_lsn();
        self.drive(last, Need::Durable)?;
        let mut state = self.lock();
        // Commits that landed after the drive above (a round that only wrote
        // or barrier-synced) must be durable before their segment stops being
        // the one strict commits sync.
        loop {
            while state.leader {
                state = self
                    .turn
                    .wait(state)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            self.health.check()?;
            if state.durable >= state.written {
                break;
            }
            let active = state.active;
            let written = state.written;
            let leader = Leadership::take(self, state);
            let synced = sync_full(self.media.as_ref(), &active.name());
            state = leader.finish();
            if let Err(error) = synced {
                self.health.fuse(&error);
                return Err(error);
            }
            state.ordered = state.ordered.max(written);
            state.durable = state.durable.max(written);
        }
        let header_len = usize_to_u64(SEGMENT_HEADER_BYTES);
        if state.active_len > header_len && state.tail.is_empty() {
            let next = Segment {
                index: state.active.index + 1,
                first_lsn: state.written + 1,
            };
            if let Err(error) = self.create_segment(next) {
                self.health.fuse(&error);
                return Err(error);
            }
            if let Some(hold) = &mut state.hold {
                hold.roll(next.index);
            }
            state.roll_to(next);
            state.active_len = header_len;
        }
        Ok(state.durable)
    }

    pub(crate) fn last_lsn(&self) -> u64 {
        self.lock().next_lsn - 1
    }

    pub(crate) fn synced_through(&self) -> u64 {
        self.lock().durable
    }
}
