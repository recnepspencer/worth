//! Publication: the one path by which a root delta becomes visible.
//!
//! Under the lanes of the branches it moves, the delta is decided against
//! the newest root, staged (its head, indexes and derived graph built) and
//! encoded; no other branch waits on any of it. The home lane is then held
//! only to take the next log position, splice the staged delta onto the
//! newest root and append its record to the WAL, which may spill. Outside
//! the home lane the record is synced if its branch asks for it — the store's
//! group commit lets syncs of several branches share one flush — and the
//! delta is shown to readers (see [`super::shown`]). Readers never see a
//! change a power loss could take back from a durable branch, and no branch
//! waits for another branch's sync to show its own memory-only work.
//!
//! A delta decided before another delta wrote home rows, or changed the set
//! of branches, is decided again under the home lane against the newest
//! root before it is spliced: the newest home rows may refuse it. Branch
//! state cannot have moved: the lanes held it.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use worth_id::{BranchId, CommitSeq, Stamp};
use worth_store::{Commit, Durability, Error as StoreError};
use worth_value::{encode_column, Timestamp};

use super::close::WriterGuard;
use super::lanes::LaneSet;
use super::receipt::{CommitOutcome, Receipt};
use super::shown::Showing;
use super::Home;
use crate::commit::{
    splice, stage, DbRoot, LogPosition, LoggedDelta, Observations, RootDelta, Staged,
};
use crate::git::{DurabilityPolicy, Snapshot};
use crate::lifecycle::{GatePass, GatedOp};
use crate::Error;

/// Whether `delta` must survive a power loss before it is shown.
fn needs_sync(root: &DbRoot, delta: &RootDelta, staged: &Staged) -> bool {
    let durable = |branch: &BranchId| {
        root.branches
            .get(branch)
            .is_none_or(|reference| reference.durability == DurabilityPolicy::PowerLossDurable)
    };
    match delta {
        RootDelta::Commit(commit, _) => durable(&commit.branch) || staged.touches_home(),
        RootDelta::Move { branch, .. } => durable(branch) || staged.touches_home(),
        RootDelta::Fork { durability, .. } => *durability == DurabilityPolicy::PowerLossDurable,
        RootDelta::Delete { branch, home } => durable(branch) || !home.is_empty(),
        RootDelta::Home { .. } | RootDelta::Incarnation { .. } => true,
    }
}

/// A delta decided, staged and encoded, waiting for the home lane.
struct Prepared {
    bytes: Vec<u8>,
    staged: Staged,
    sync: bool,
}

/// What deciding a delta came to.
enum Decided<E> {
    Nothing,
    Refused(E),
    NoEffect(Error),
    Ready(Prepared),
}

/// The decider of a publication: `None` when there is nothing to do. It may
/// run twice — again under the home lane when home rows moved first.
pub(crate) type Decision = Option<(RootDelta, Option<Snapshot>)>;

impl Home {
    /// Decides a delta under `lanes` and publishes it, behind the fence of
    /// the operation `pass` admitted: a drain (a report settling an effect
    /// already in flight, a gesture's cancellation) is still admitted while
    /// the home closes, until it is sealed.
    pub(crate) fn publish<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        observations: &Observations,
        lease_deadline: Option<Timestamp>,
        decide: impl FnMut(&DbRoot) -> Result<Decision, Error>,
    ) -> CommitOutcome {
        self.publish_decided(pass, lanes, decide, observations, lease_deadline)
            .unwrap_or_else(CommitOutcome::ProvenNoEffect)
    }

    fn prepare<E: From<Error>>(
        &self,
        base: &DbRoot,
        lanes: &LaneSet,
        decide: &mut impl FnMut(&DbRoot) -> Result<Decision, E>,
    ) -> Decided<E> {
        let (mut delta, sealed) = match decide(base) {
            Ok(Some(decided)) => decided,
            Ok(None) => return Decided::Nothing,
            Err(refused) => return Decided::Refused(refused),
        };
        if let Err(error) = self.bind_effect_policy(base, &mut delta) {
            return Decided::NoEffect(error);
        }
        let staged = match stage(base, &self.shared.schema, &delta, sealed) {
            Ok(staged) => staged,
            Err(refused) => return Decided::NoEffect(refused),
        };
        if !lanes.covers(&staged.footprint) {
            return Decided::NoEffect(Error::Corrupt(
                "a delta moves a branch whose lane its operation does not hold",
            ));
        }
        // The record carries the authority clock read now, at least every
        // reading handed out before it, so a reopen replaying it never
        // reads the clock earlier, whether or not this write decided
        // anything by time. A failing wall clock falls back to the latch
        // rather than refusing a commit.
        let clock = match self.now() {
            Ok(now) => now.unix_micros(),
            Err(_) => self.shared.latest.load(Ordering::SeqCst),
        };
        let logged = LoggedDelta { clock, delta };
        match encode_column(&logged) {
            Ok(bytes) => Decided::Ready(Prepared {
                bytes: bytes.into_vec(),
                sync: needs_sync(base, &logged.delta, &staged),
                staged,
            }),
            Err(refused) => Decided::NoEffect(refused.into()),
        }
    }

    /// [`Home::publish`], returning a refusal of `decide` as it was
    /// raised, in the caller's error type, before anything is written.
    fn publish_decided<Op: GatedOp, E: From<Error>>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        mut decide: impl FnMut(&DbRoot) -> Result<Decision, E>,
        observations: &Observations,
        lease_deadline: Option<Timestamp>,
    ) -> Result<CommitOutcome, E> {
        let (base, version) = match self.enter_writer(pass) {
            Ok(writer) => (writer.root.clone(), writer.home_version),
            Err(refused) => return Ok(CommitOutcome::ProvenNoEffect(refused)),
        };
        let decided = self.prepare(&base, lanes, &mut decide);
        let writer = match self.enter_writer(pass) {
            Ok(writer) => writer,
            Err(refused) => return Ok(CommitOutcome::ProvenNoEffect(refused)),
        };
        if writer.home_version != version
            && (matches!(decided, Decided::Ready(_))
                || matches!(decided, Decided::Nothing) && !observations.is_empty())
        {
            let base = writer.root.clone();
            let decided = self.prepare(&base, lanes, &mut decide);
            return self.publish_prepared(writer, base, decided, observations, lease_deadline);
        }
        self.publish_prepared(writer, base, decided, observations, lease_deadline)
    }

    /// Decides a delta once, under the home lane, and publishes it: for
    /// home-wide metadata — records, branch creation and deletion, the
    /// effect ledger — whose decider may run only once.
    pub(crate) fn publish_home<Op: GatedOp, E: From<Error>>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        decide: impl FnOnce(&Arc<DbRoot>) -> Result<Decision, E>,
    ) -> Result<CommitOutcome, E> {
        let writer = match self.enter_writer(pass) {
            Ok(writer) => writer,
            Err(refused) => return Ok(CommitOutcome::ProvenNoEffect(refused)),
        };
        let base = writer.root.clone();
        let mut once = Some(decide);
        let decided = self.prepare(&base, lanes, &mut |_| match once.take() {
            Some(decide) => decide(&base),
            None => Err(Error::Poisoned.into()),
        });
        self.publish_prepared(writer, base, decided, &Observations::default(), None)
    }

    /// Judge both deadlines at one instant under the writer. With observations,
    /// sample only after locking the last revision. Without them, check a lease
    /// directly because an empty observation set needs no clock reading.
    fn check_publication_time(
        &self,
        observations: &Observations,
        lease_deadline: Option<Timestamp>,
    ) -> Result<(), Error> {
        let now = || {
            let at = self.now()?;
            if lease_deadline.is_some_and(|deadline| at >= deadline) {
                return Err(Error::LeaseChanged);
            }
            Ok(at)
        };
        if observations.is_empty() && lease_deadline.is_some() {
            now().map(drop)
        } else {
            observations.check_fresh(now)
        }
    }

    /// Splices and appends a decided delta under the home lane `writer`,
    /// then syncs and shows it outside the home lane.
    fn publish_prepared<E>(
        &self,
        mut writer: WriterGuard<'_>,
        base: Arc<DbRoot>,
        decided: Decided<E>,
        observations: &Observations,
        lease_deadline: Option<Timestamp>,
    ) -> Result<CommitOutcome, E> {
        let shared = &self.shared;
        let mut prepared = match decided {
            Decided::Ready(prepared) => prepared,
            Decided::Nothing => {
                return Ok(
                    match self.check_publication_time(observations, lease_deadline) {
                        Ok(()) => CommitOutcome::Committed(Receipt::unchanged()),
                        Err(refused) => CommitOutcome::ProvenNoEffect(refused),
                    },
                )
            }
            Decided::Refused(refused) => return Err(refused),
            Decided::NoEffect(refused) => return Ok(CommitOutcome::ProvenNoEffect(refused)),
        };
        // What readers saw before this delta: a live watch is told only
        // what shown roots disclose, never through an unshown grant.
        let seen = self.root();
        let lsn = shared.store.last_lsn().get() + 1;
        let at = LogPosition {
            lsn,
            stamp: Stamp::new(shared.store.epoch(), CommitSeq::new(lsn)),
        };
        let mut next = (*writer.root).clone();
        let effects = match splice(&mut next, &mut prepared.staged, at) {
            Ok(effects) => effects,
            Err(refused) => return Ok(CommitOutcome::ProvenNoEffect(refused)),
        };
        // This check under the writer is the decision point. Release all
        // revisions before even a MemoryOnly append, which can spill to disk.
        if let Err(refused) = self.check_publication_time(observations, lease_deadline) {
            return Ok(CommitOutcome::ProvenNoEffect(refused));
        }
        let appended = match shared
            .store
            .commit(&prepared.bytes, Durability::MemoryOnly, ())
        {
            Ok(appended) if appended.lsn().get() == lsn => appended,
            Ok(_) => {
                writer.poisoned = true;
                return Ok(CommitOutcome::Indeterminate(Error::Corrupt(
                    "the WAL assigned an unexpected position",
                )));
            }
            Err(failed @ StoreError::TooLarge { .. }) => {
                return Ok(CommitOutcome::ProvenNoEffect(failed.into()))
            }
            Err(failed) => {
                writer.poisoned = true;
                return Ok(CommitOutcome::Indeterminate(failed.into()));
            }
        };
        let staged = Arc::new(prepared.staged);
        let root = Arc::new(next);
        if staged.touches_home() || staged.moves_branch_set() {
            writer.home_version += 1;
        }
        if let Some(log) = writer.since_checkpoint.as_mut() {
            log.push((Arc::clone(&staged), at));
        }
        let showing = Showing {
            posture: self.posture_change(lsn, &staged, (&writer.root, &root)),
            ready: !prepared.sync,
            ordered: staged.touches_home() || staged.moves_branch_set(),
        };
        writer.root = root;
        let shown = self.show(&mut writer, |shown, roots| {
            shown.admit(roots, Arc::clone(&staged), at, showing)
        });
        drop(writer);
        match shown {
            Ok(wakes) => wakes.notify(),
            Err(failed) => return Ok(CommitOutcome::Indeterminate(self.poisoned_by(failed))),
        }
        if prepared.sync {
            if let Commit::Pending(pending) = appended
                && let Err(failed) = shared.store.make_durable(pending)
            {
                return Ok(CommitOutcome::Indeterminate(
                    self.poisoned_by(failed.into()),
                ));
            }
            shared.synced.fetch_max(lsn, Ordering::AcqRel);
            if let Err(failed) = self.synced_through(lsn) {
                return Ok(CommitOutcome::Indeterminate(failed));
            }
        }
        if let Err(failed) = self.await_shown(lsn) {
            return Ok(CommitOutcome::Indeterminate(failed));
        }
        if let (Some(branch), false, Ok(seen), Ok(shown)) =
            (staged.branch, staged.changes.is_empty(), seen, self.root())
        {
            // The branch's lane, held until now, keeps its head between
            // the two shown roots this delta's own.
            self.notify_live(branch, &seen, &shown, &staged.changes);
        }
        if staged.moves_reconciliation(&base) {
            self.reconciliation_moved();
        }
        Ok(CommitOutcome::Committed(Receipt {
            commit: staged.commit,
            branch: staged.branch,
            lsn,
            effects,
            ..Receipt::unchanged()
        }))
    }
}
