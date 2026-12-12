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

use worth_id::BranchId;
use worth_value::encode_column;

use super::lanes::LaneSet;
use super::Home;
use crate::commit::{stage, DbRoot, LoggedDelta, RootDelta, Staged};
use crate::git::{DurabilityPolicy, Snapshot};
use crate::Error;
pub(super) use cut::Details;
pub(in crate::home) use cut::ProviderCall;
pub use cut::{Dispatch, Probe, ProviderAttempt, Receipt};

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
    fn prepare<E: From<Error>>(
        &self,
        base: &DbRoot,
        lanes: &LaneSet,
        decide: impl FnOnce(&DbRoot) -> Result<Decision, E>,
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

    /// Judge both deadlines at one instant under the writer. With observations,
    /// sample only after locking the last revision. Without them, check a lease
    /// directly because an empty observation set needs no clock reading.
    fn check_publication_time(
        &self,
        action: Option<&super::group::Submission>,
    ) -> Result<(), Error> {
        let Some(action) = action else { return Ok(()) };
        let observations = &action.prepared.observations;
        let lease_deadline = action.lease_deadline;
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
}
