//! Publication: the one path by which a root delta becomes visible.
//!
//! A lone caller stages and encodes under its branch lanes. A queued group
//! decides each sealed action under the home lane against the preceding
//! successful splice. Both paths append under the home lane. Outside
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

mod cut;

use std::sync::atomic::Ordering;
use std::sync::Arc;

use worth_id::BranchId;
use worth_value::{encode_column, Timestamp};

use super::close::WriterGuard;
use super::group::Submission;
use super::lanes::LaneSet;
use super::posture::PostureWakes;
use super::receipt::CommitOutcome;
use super::Home;
use crate::commit::{stage, DbRoot, LoggedDelta, Observations, RootDelta, Staged};
use crate::git::{DurabilityPolicy, Snapshot};
use crate::lifecycle::{CloseOp, GatePass, GatedOp, OpenOp};
use crate::Error;
use cut::Cut;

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
        lanes: LaneSet,
        observations: &Observations,
        lease_deadline: Option<Timestamp>,
        decide: impl FnMut(&DbRoot) -> Result<Decision, Error>,
    ) -> CommitOutcome {
        let mut wakes = PostureWakes::default();
        let result = self.publish_decided(
            pass,
            &lanes,
            decide,
            observations,
            lease_deadline,
            &mut wakes,
        );
        self.release_lanes(lanes, wakes);
        result.unwrap_or_else(CommitOutcome::ProvenNoEffect)
    }

    /// The idle queue leader owns a single branch and delivers wakes
    /// only after handing off admission.
    pub(super) fn publish_one<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        action: Submission,
        wakes: &mut PostureWakes,
    ) -> CommitOutcome {
        let lanes = match self.lanes(&[action.branch]) {
            Ok(lanes) => lanes,
            Err(error) => return CommitOutcome::ProvenNoEffect(error),
        };
        self.publish_decided(
            pass,
            &lanes,
            action.decide,
            &action.observations,
            action.lease_deadline,
            wakes,
        )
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
        wakes: &mut PostureWakes,
    ) -> Result<CommitOutcome, E> {
        if self.is_voter() {
            return self.publish_voter(pass, lanes, observations, lease_deadline, wakes, |base| {
                self.prepare(base, lanes, &mut decide)
            });
        }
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
            return self.publish_prepared(
                writer,
                decided,
                observations,
                lease_deadline,
                wakes,
                false,
            );
        }
        self.publish_prepared(writer, decided, observations, lease_deadline, wakes, false)
    }

    /// Decides a delta once, under the home lane, and publishes it: for
    /// home-wide metadata — records, branch creation and deletion, the
    /// effect ledger — whose decider may run only once.
    pub(crate) fn publish_home<Op: GatedOp, E: From<Error>>(
        &self,
        pass: &GatePass<Op>,
        lanes: LaneSet,
        decide: impl FnOnce(&Arc<DbRoot>) -> Result<Decision, E>,
    ) -> Result<CommitOutcome, E> {
        if self.is_voter() {
            let mut wakes = PostureWakes::default();
            let mut once = Some(decide);
            let result = self.publish_voter(
                pass,
                &lanes,
                &Observations::default(),
                None,
                &mut wakes,
                |base| {
                    self.prepare(base, &lanes, &mut |_| {
                        once.take().ok_or(Error::Poisoned)?(base)
                    })
                },
            );
            self.release_lanes(lanes, wakes);
            return result;
        }
        let writer = match self.enter_writer(pass) {
            Ok(writer) => writer,
            Err(refused) => return Ok(CommitOutcome::ProvenNoEffect(refused)),
        };
        let base = writer.root.clone();
        let mut once = Some(decide);
        let decided = self.prepare(&base, &lanes, &mut |_| match once.take() {
            Some(decide) => decide(&base),
            None => Err(Error::Poisoned.into()),
        });
        let mut wakes = PostureWakes::default();
        // A concurrent close cannot give a normal write maintenance capacity.
        let maintenance = matches!(Op::LIFECYCLE, OpenOp::LIFECYCLE | CloseOp::LIFECYCLE);
        let result = self.publish_prepared(
            writer,
            decided,
            &Observations::default(),
            None,
            &mut wakes,
            maintenance,
        );
        self.release_lanes(lanes, wakes);
        result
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
        if observations.is_empty() && observations.valid_until.is_none() && lease_deadline.is_some()
        {
            now().map(drop)
        } else {
            observations.check_fresh(now)
        }
    }

    /// Splices and appends a decided delta under the home lane `writer`,
    /// then syncs and shows it outside the home lane.
    fn publish_prepared<E>(
        &self,
        writer: WriterGuard<'_>,
        decided: Decided<E>,
        observations: &Observations,
        lease_deadline: Option<Timestamp>,
        wakes: &mut PostureWakes,
        maintenance: bool,
    ) -> Result<CommitOutcome, E> {
        let mut cut = Cut::new(self, &writer.root, maintenance);
        let outcome = cut.accept(self, decided, observations, lease_deadline)?;
        Ok(match cut.flush(self, writer, wakes) {
            Ok(()) => outcome,
            Err(failed) => CommitOutcome::append_failure(failed),
        })
    }
}
