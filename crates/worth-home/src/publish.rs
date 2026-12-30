//! Branch lanes stabilize each decision through visibility. Queued submissions decide
//! against their predecessor under the home lane. A lone writer rechecks intervening
//! home changes there before append. Sync runs outside that lane. [`super::shown`]
//! orders visibility by durability so unrelated memory-only work can proceed.

mod cut;
mod driving;
pub(crate) mod group;
mod receipt;
use super::{blob_gc::Reachability, lanes::LaneSet, Home};
use crate::Error;
pub(super) use cut::Details;
pub(crate) use cut::ProviderCall;
pub use cut::{Dispatch, Probe, ProviderAttempt, Receipt};
pub use driving::{DriveReport, EffectDriver, ProviderFence};
pub use receipt::CommitOutcome;
use worth_id::BranchId;
use worth_relational::{
    stage, DbRoot, DurabilityPolicy, LoggedDelta, PreparedLog, RefOp, RootDelta, Snapshot, Staged,
    SystemCluster, Validity,
};
use worth_store::Store;

/// Whether `delta` writes only evictable, recomputable tier-2 memo rows
/// (`MemoPutOp` saves). Missing memos after a crash simply miss and recompute;
/// memo deletions (`retire_memos`) stay synchronous so reclamation stays fenced.
fn is_memo_save_only(delta: &RootDelta) -> bool {
    matches!(
        delta,
        RootDelta::Transaction {
            ops,
            writes,
            effects,
        } if ops.is_empty()
            && effects.is_empty()
            && !writes.is_empty()
            && writes
                .iter()
                .all(|w| w.key.cluster() == SystemCluster::Memo.id() && w.after.is_some())
    )
}

/// Whether `delta` must survive a power loss before it is shown.
fn needs_sync(root: &DbRoot, delta: &RootDelta, staged: &Staged) -> bool {
    if is_memo_save_only(delta) {
        return false;
    }
    let durable = |branch: &BranchId| {
        root.branches
            .get(branch)
            .is_none_or(|reference| reference.durability == DurabilityPolicy::PowerLossDurable)
    };
    delta.ops().is_empty()
        || delta.ops().iter().any(|op| match op {
            RefOp::OpenRef { durability, .. } => *durability == DurabilityPolicy::PowerLossDurable,
            RefOp::CloseRef { branch } => durable(branch) || delta.writes().next().is_some(),
            RefOp::MoveRef { branch, .. } | RefOp::SetSharing { branch, .. } => {
                durable(branch) || staged.touches_home()
            }
            RefOp::PublishCommit(commit) => durable(&commit.branch) || staged.touches_home(),
            RefOp::UpdateGestureLink { .. } => false,
        })
}

/// `delta` encoded as the WAL record that would publish it, refused as the
/// store refuses a record past its commit ceiling of `max_commit_bytes`. A
/// commit and its preview both pass here. It is the last size refusal with
/// proof of no effect: the same error from media during append is ambiguous.
pub(crate) fn record(delta: RootDelta, max_commit_bytes: u64) -> Result<PreparedLog, Error> {
    let log = LoggedDelta::prepare(delta)?;
    Store::validate_record_within(log.bytes(), max_commit_bytes)?;
    Ok(log.pack()?)
}

/// A delta decided, staged and encoded, waiting for the home lane.
struct Prepared {
    event: Option<crate::TransactionEvent>,
    validity: Validity,
    /// The blobs the delta names, taken from it before it is encoded
    /// while an archive hold is active.
    named: Option<Reachability>,
    log: worth_relational::PreparedLog,
    staged: Staged,
    sync: bool,
    write_through: bool,
    /// The delta's cells whose spilled bytes are still in memory, stored
    /// by the cut that admits the delta (see `Batch::add`).
    spills: Vec<worth_relational::StoredCell>,
}

/// What deciding a delta came to.
enum Decided<E> {
    Nothing(Validity),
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
        decide: impl FnOnce(&DbRoot, &mut Validity) -> Result<Decision, E>,
    ) -> Decided<E> {
        let mut validity = Validity::default();
        let change = match decide(base, &mut validity) {
            Ok(Some(decided)) => decided,
            Ok(None) => return Decided::Nothing(validity),
            Err(refused) => return Decided::Refused(refused),
        };
        match self.prepare_delta(base, lanes, change, validity) {
            Ok(prepared) => Decided::Ready(prepared),
            Err(error) => Decided::NoEffect(error),
        }
    }
    fn prepare_delta(
        &self,
        base: &DbRoot,
        lanes: &LaneSet,
        (mut delta, sealed): (RootDelta, Option<Snapshot>),
        validity: Validity,
    ) -> Result<Prepared, Error> {
        self.bind_effect_policy(base, &mut delta)?;
        let staged = stage(base, &self.shared.schema, &delta, sealed)?;
        if !lanes.covers(&staged.footprint) {
            return Err(Error::Corrupt(
                "a delta moves a branch whose lane its operation does not hold",
            ));
        }
        let write_through = is_memo_save_only(&delta);
        Ok(Prepared {
            event: crate::TransactionEvent::staged(&delta, &validity),
            named: self
                .store()
                .archive_holding()
                .then(|| Reachability::direct(&delta))
                .transpose()?,
            sync: needs_sync(base, &delta, &staged),
            write_through,
            spills: delta.unflushed(),
            log: record(delta, self.store().max_commit_bytes())?,
            staged,
            validity,
        })
    }
    fn check_publication_time(
        &self,
        action: Option<&group::Submission>,
        (base, next): (&DbRoot, &DbRoot),
        movement: &Validity,
        maintenance: bool,
        touches_home: bool,
    ) -> Result<i64, Error> {
        // Every principal needs a sample, but only a decision relying on
        // time needs a wall clock caught up to the covered floor.
        let sample = || {
            let at = self.shared.clock.sample()?;
            let timed = movement.has_deadline()
                || action.is_some_and(|a| a.lease_deadline.is_some() || a.prepared.has_deadline());
            let gates = action
                .and_then(|a| a.prepared.gate_fence())
                .or(movement.gates.as_deref());
            at.publication(|| {
                if timed {
                    return Ok(true);
                }
                match gates {
                    Some(gate) => gate.depends_on_time(self.schema(), base, next),
                    None => Ok(false),
                }
            })
        };
        let Some(action) = action else {
            return if maintenance && !movement.has_deadline() && movement.gates.is_none() {
                Ok(self.shared.clock.maintenance_floor())
            } else {
                let at = movement.check(sample()?)?;
                if let Some((actor, ability)) = movement.branch {
                    worth_relational::require_branch_right(
                        base,
                        &self.shared.schema,
                        Some(actor.as_of(at)),
                        ability,
                    )?;
                }
                Ok(at.unix_micros())
            };
        };
        let prepared = &action.prepared;
        if !touches_home
            && !action.requires_time
            && action.lease_deadline.is_none()
            && prepared.unobserved()
            && !movement.has_deadline()
            && movement.gates.is_none()
        {
            return Ok(self.shared.clock.maintenance_floor());
        }
        let at = prepared.check_fresh(sample, action.lease_deadline)?;
        movement.check(at)?;
        Ok(at.unix_micros())
    }
}
