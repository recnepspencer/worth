//! The leader/follower group-commit cohort queue.
//!
//! A committer encodes its frame into the [`UnflushedWalTail`] under the log
//! lock, then waits for the durability it asked for. If no leader is active
//! it becomes the leader: it takes a cohort from the tail, releases the lock,
//! writes the cohort and performs one sync for every waiter's strongest
//! demand. Followers that arrive meanwhile only append to the tail, so one
//! sync settles a whole cohort. A failed write or sync poisons the log: every
//! waiter is refused and nothing is reported durable that might not be.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use worth_id::HomeId;

use crate::media::sync_full;
use crate::wal::frame::{encode_frame, encode_segment_header, frame_len, SEGMENT_HEADER_BYTES};
use crate::wal::segments::{retirable, Segment, WAL_DIR};
use crate::wal::tail::{TailBatch, UnflushedWalTail};
use crate::{
    AchievedDurability, Error, Media, StorageBudgetEnvelope, StorageRequest, StorageUsage,
    SyncStrength,
};

/// How large a cohort one leader writes before it syncs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WalGroupCommitPolicy {
    max_cohort_records: usize,
    max_cohort_bytes: usize,
}

impl Default for WalGroupCommitPolicy {
    fn default() -> Self {
        Self {
            max_cohort_records: 512,
            max_cohort_bytes: 8 << 20,
        }
    }
}

impl WalGroupCommitPolicy {
    /// A policy; both limits must be at least one.
    pub fn new(max_cohort_records: usize, max_cohort_bytes: usize) -> Result<Self, Error> {
        if max_cohort_records == 0 || max_cohort_bytes == 0 {
            return Err(Error::InvalidConfig {
                reason: "cohort limits must be at least one",
            });
        }
        Ok(Self {
            max_cohort_records,
            max_cohort_bytes,
        })
    }

    pub fn max_cohort_records(&self) -> usize {
        self.max_cohort_records
    }

    pub fn max_cohort_bytes(&self) -> usize {
        self.max_cohort_bytes
    }
}

/// How far a waiter needs its frame to have gone.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Need {
    Written,
    Ordered,
    Durable,
}

/// Where the open segment stands.
pub(crate) struct WalTip {
    pub(crate) chain: Vec<Segment>,
    pub(crate) active_len: u64,
    pub(crate) last_lsn: u64,
}

struct WalState {
    next_lsn: u64,
    tail: UnflushedWalTail,
    written: u64,
    ordered: u64,
    durable: u64,
    leader: bool,
    demand: Need,
    poisoned: bool,
    chain: Vec<Segment>,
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
    policy: WalGroupCommitPolicy,
    segment_bytes: u64,
    envelope: StorageBudgetEnvelope,
    state: Mutex<WalState>,
    turn: Condvar,
}

/// The settings a log is opened with.
pub(crate) struct WalSettings {
    pub(crate) home: HomeId,
    pub(crate) epoch: u32,
    pub(crate) policy: WalGroupCommitPolicy,
    pub(crate) segment_bytes: u64,
    pub(crate) envelope: StorageBudgetEnvelope,
}

impl WalLog {
    pub(crate) fn open(media: Arc<dyn Media>, settings: WalSettings, tip: WalTip) -> Self {
        let state = WalState {
            next_lsn: tip.last_lsn + 1,
            tail: UnflushedWalTail::default(),
            written: tip.last_lsn,
            ordered: tip.last_lsn,
            durable: tip.last_lsn,
            leader: false,
            demand: Need::Written,
            poisoned: false,
            chain: tip.chain,
            active_len: tip.active_len,
        };
        Self {
            media,
            home: settings.home,
            epoch: settings.epoch,
            policy: settings.policy,
            segment_bytes: settings.segment_bytes,
            envelope: settings.envelope,
            state: Mutex::new(state),
            turn: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, WalState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Assigns the next LSN to `payload` and drives it to `need` (`None`:
    /// leave it in the tail unless the tail is over its byte budget).
    pub(crate) fn append(&self, payload: &[u8], need: Option<Need>) -> Result<u64, Error> {
        let (lsn, spill) = {
            let mut state = self.lock();
            if state.poisoned {
                return Err(Error::Poisoned);
            }
            let lsn = state.next_lsn;
            state.next_lsn = lsn.checked_add(1).ok_or(Error::Exhausted)?;
            let usage = StorageUsage {
                wal_tail: state.tail.len_bytes() as u64,
                ..StorageUsage::default()
            };
            let spill = !self.envelope.admits(
                &usage,
                StorageRequest::WalTail(frame_len(payload.len()) as u64),
            );
            let epoch = self.epoch;
            state
                .tail
                .push(lsn, |out| encode_frame(out, lsn, epoch, payload));
            (lsn, spill)
        };
        match need {
            Some(need) => self.drive(lsn, need)?,
            None if spill => self.drive(lsn, Need::Written)?,
            None => {}
        }
        Ok(lsn)
    }

    /// Drives every frame through `lsn` to `need`.
    /// Refuses an LSN this log never assigned (a commit of another log).
    pub(crate) fn drive(&self, lsn: u64, need: Need) -> Result<(), Error> {
        let mut state = self.lock();
        if lsn >= state.next_lsn {
            return Err(Error::ForeignCommit);
        }
        loop {
            if state.poisoned {
                return Err(Error::Poisoned);
            }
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
            state.leader = true;
            let round_need = need.max(std::mem::replace(&mut state.demand, Need::Written));
            let batch = state
                .tail
                .take(self.policy.max_cohort_records, self.policy.max_cohort_bytes);
            let active = *state
                .chain
                .last()
                .expect("an open log has an active segment");
            let active_len = state.active_len;
            drop(state);
            let outcome = self.write_round(&batch, round_need, active, active_len);
            state = self.lock();
            state.leader = false;
            match outcome {
                Ok(round) => {
                    Self::apply(&mut state, &batch, round);
                    let keep =
                        usize::try_from(self.envelope.wal_tail_bytes()).unwrap_or(usize::MAX);
                    state.tail.recycle(batch, keep);
                }
                Err(error) => {
                    state.poisoned = true;
                    self.turn.notify_all();
                    return Err(error);
                }
            }
            self.turn.notify_all();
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
        state.chain.extend(round.new_segments);
        state.active_len = round.active_len;
    }

    /// Writes one cohort, rolling segments at the size limit, then syncs.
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
        for &(lsn, frame) in &batch.frames {
            let pending = (run_end - run_start) as u64;
            // Roll once the open segment holds frames (written, or pending in
            // this round) and the next frame would overflow it.
            if len + pending > SEGMENT_HEADER_BYTES as u64
                && len + pending + frame as u64 > self.segment_bytes
            {
                self.media
                    .append(&active.name(), &batch.bytes[run_start..run_end])?;
                sync_full(self.media.as_ref(), &active.name())?;
                rolled_through = Some(lsn - 1);
                active = Segment {
                    index: active.index + 1,
                    first_lsn: lsn,
                };
                self.create_segment(active)?;
                new_segments.push(active);
                (len, run_start) = (SEGMENT_HEADER_BYTES as u64, run_end);
            }
            run_end += frame;
        }
        if run_end > run_start {
            self.media
                .append(&active.name(), &batch.bytes[run_start..run_end])?;
            len += (run_end - run_start) as u64;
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
        while state.leader {
            state = self
                .turn
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        if state.poisoned {
            return Err(Error::Poisoned);
        }
        let active = *state
            .chain
            .last()
            .expect("an open log has an active segment");
        if state.active_len > SEGMENT_HEADER_BYTES as u64 && state.tail.is_empty() {
            let next = Segment {
                index: active.index + 1,
                first_lsn: state.written + 1,
            };
            if let Err(error) = self.create_segment(next) {
                state.poisoned = true;
                return Err(error);
            }
            state.chain.push(next);
            state.active_len = SEGMENT_HEADER_BYTES as u64;
        }
        Ok(state.durable)
    }

    pub(crate) fn last_lsn(&self) -> u64 {
        self.lock().next_lsn - 1
    }

    pub(crate) fn reached(&self, lsn: u64, need: Need) -> bool {
        self.lock().reached(lsn, need)
    }

    /// The segments a checkpoint through `cutoff` retires, and the index of
    /// the first segment it keeps.
    pub(crate) fn retirement(&self, cutoff: u64) -> (Vec<Segment>, u64) {
        let state = self.lock();
        let count = retirable(&state.chain, cutoff);
        (state.chain[..count].to_vec(), state.chain[count].index)
    }

    /// Forgets segments a published checkpoint retired.
    pub(crate) fn forget(&self, retired: &[Segment]) {
        let mut state = self.lock();
        state.chain.retain(|segment| !retired.contains(segment));
    }
}

/// Writes a segment header, syncs it, and publishes the name.
pub(crate) fn create_segment(
    media: &dyn Media,
    home: HomeId,
    segment: Segment,
) -> Result<(), Error> {
    let name = segment.name();
    media.append(&name, &encode_segment_header(home, segment.first_lsn))?;
    sync_full(media, &name)?;
    media.sync_namespace(WAL_DIR)
}
