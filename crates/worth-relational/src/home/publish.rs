//! Publication: the one path by which a root delta becomes visible. Under
//! the writer lock the delta is decided against the newest root, applied,
//! and appended to the WAL in memory; outside the lock the record is made
//! durable when its branch (or an earlier record) asks for it, and only
//! then is the new root shown to readers. Readers never see a change that a
//! power loss could take back from a durable branch.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use worth_id::{BranchId, CommitId, CommitSeq, Stamp};
use worth_store::{Commit, Durability, Error as StoreError};
use worth_value::encode_column;

use super::close::Fence;
use super::Home;
use crate::commit::{apply, CommitStage, DbRoot, LogPosition, RootDelta};
use crate::derived::DerivedReport;
use crate::git::{DurabilityPolicy, Snapshot};
use crate::Error;

/// What a committed delta did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Receipt {
    pub(crate) commit: Option<CommitId>,
    pub(crate) branch: Option<BranchId>,
    pub(crate) lsn: u64,
    pub(crate) effects: Vec<u64>,
    pub(crate) derived: DerivedReport,
    pub(crate) stages: Vec<CommitStage>,
    pub(crate) affected: usize,
}

impl Receipt {
    /// The commit published, or the branch head moved to.
    pub fn commit(&self) -> Option<CommitId> {
        self.commit
    }

    pub fn branch(&self) -> Option<BranchId> {
        self.branch
    }

    /// The WAL position of the record; `0` when nothing was written.
    pub fn lsn(&self) -> u64 {
        self.lsn
    }

    /// The ids of the effects the delta enqueued.
    pub fn effects(&self) -> &[u64] {
        &self.effects
    }

    /// Whether anything was published.
    pub fn changed(&self) -> bool {
        self.lsn != 0
    }

    /// What settling the commit's derived outputs did.
    pub fn derived(&self) -> DerivedReport {
        self.derived
    }

    /// The commit pipeline's stages this commit ran, in order.
    pub fn stages(&self) -> &[CommitStage] {
        &self.stages
    }

    /// How many partitions the commit's writes reach through relations
    /// without the action having opened them.
    pub fn affected_scopes(&self) -> usize {
        self.affected
    }
}

/// What became of a commit. A refusal before the WAL append proves the
/// home unchanged; a failure after it leaves the outcome to recovery.
#[derive(Debug)]
pub enum CommitOutcome {
    Committed(Receipt),
    ProvenNoEffect(Error),
    Indeterminate(Error),
}

impl CommitOutcome {
    pub fn into_result(self) -> Result<Receipt, Error> {
        match self {
            Self::Committed(receipt) => Ok(receipt),
            Self::ProvenNoEffect(error) | Self::Indeterminate(error) => Err(error),
        }
    }

    pub fn is_committed(&self) -> bool {
        matches!(self, Self::Committed(_))
    }
}

/// Whether `delta` must survive a power loss before it is shown.
fn needs_sync(root: &DbRoot, delta: &RootDelta) -> bool {
    let durable = |branch: &BranchId| {
        root.branches
            .get(branch)
            .is_none_or(|reference| reference.durability == DurabilityPolicy::PowerLossDurable)
    };
    match delta {
        RootDelta::Commit(commit) => {
            durable(&commit.branch) || !commit.home.is_empty() || !commit.effects.is_empty()
        }
        RootDelta::Move {
            branch,
            home,
            effects,
            ..
        } => durable(branch) || !home.is_empty() || !effects.is_empty(),
        RootDelta::Fork { durability, .. } => *durability == DurabilityPolicy::PowerLossDurable,
        RootDelta::Delete { branch } => durable(branch),
        RootDelta::Home { .. } | RootDelta::Incarnation(_) => true,
    }
}

impl Home {
    /// Decides a delta against the newest root under the writer lock and
    /// publishes it. `decide` answers `None` when there is nothing to do.
    pub(crate) fn publish(
        &self,
        decide: impl FnOnce(&DbRoot) -> Result<Option<(RootDelta, Option<Snapshot>)>, Error>,
    ) -> CommitOutcome {
        self.publish_under(Fence::Open, decide)
    }

    /// [`publish`](Self::publish) for what releases a holder a closing
    /// home waits for — a report settling an effect already in flight, or
    /// a gesture's cancellation — which it still admits until sealed.
    pub(crate) fn publish_drain(
        &self,
        decide: impl FnOnce(&DbRoot) -> Result<Option<(RootDelta, Option<Snapshot>)>, Error>,
    ) -> CommitOutcome {
        self.publish_under(Fence::Drain, decide)
    }

    fn publish_under(
        &self,
        fence: Fence,
        decide: impl FnOnce(&DbRoot) -> Result<Option<(RootDelta, Option<Snapshot>)>, Error>,
    ) -> CommitOutcome {
        let shared = &self.shared;
        let mut writer = match self.writer() {
            Ok(writer) => writer,
            Err(refused) => return CommitOutcome::ProvenNoEffect(refused),
        };
        // Decided under the writer lock, as the close's census is, so no
        // publication lands after a close sealed the home.
        if let Err(closed) = self.fenced(fence) {
            return CommitOutcome::ProvenNoEffect(closed);
        }
        let base = writer.root.clone();
        let (delta, sealed) = match decide(&base) {
            Ok(Some(decided)) => decided,
            Ok(None) => {
                return CommitOutcome::Committed(Receipt {
                    commit: None,
                    branch: None,
                    lsn: 0,
                    effects: Vec::new(),
                    derived: DerivedReport::default(),
                    stages: Vec::new(),
                    affected: 0,
                })
            }
            Err(refused) => return CommitOutcome::ProvenNoEffect(refused),
        };
        let lsn = shared.store.last_lsn().get() + 1;
        let at = LogPosition {
            lsn,
            stamp: Stamp::new(shared.store.epoch(), CommitSeq::new(lsn)),
        };
        let applied = match apply(&base, &shared.schema, &delta, at, sealed) {
            Ok(applied) => applied,
            Err(refused) => return CommitOutcome::ProvenNoEffect(refused),
        };
        let bytes = match encode_column(&delta) {
            Ok(bytes) => bytes.into_vec(),
            Err(refused) => return CommitOutcome::ProvenNoEffect(refused.into()),
        };
        let sync = needs_sync(&base, &delta);
        let appended = match shared.store.commit(&bytes, Durability::MemoryOnly, ()) {
            Ok(appended) if appended.lsn().get() == lsn => appended,
            Ok(_) => {
                writer.poisoned = true;
                return CommitOutcome::Indeterminate(Error::Corrupt(
                    "the WAL assigned an unexpected position",
                ));
            }
            Err(failed @ StoreError::TooLarge { .. }) => {
                return CommitOutcome::ProvenNoEffect(failed.into())
            }
            Err(failed) => {
                writer.poisoned = true;
                return CommitOutcome::Indeterminate(failed.into());
            }
        };
        let root = Arc::new(applied.root);
        writer.root = root.clone();
        if sync {
            writer.need_sync = lsn;
        }
        let must_sync = writer.need_sync > shared.synced.load(Ordering::Acquire);
        drop(writer);
        if must_sync {
            if let Commit::Pending(pending) = appended
                && let Err(failed) = shared.store.make_durable(pending)
            {
                if let Ok(mut writer) = self.writer() {
                    writer.poisoned = true;
                }
                return CommitOutcome::Indeterminate(failed.into());
            }
            shared.synced.fetch_max(lsn, Ordering::AcqRel);
        }
        if let Ok(mut published) = shared.published.write()
            && published.1 < lsn
        {
            *published = (root.clone(), lsn);
        }
        if let (Some(branch), false) = (applied.branch, applied.changes.is_empty()) {
            self.notify_live(branch, &base, &root, &applied.changes);
        }
        CommitOutcome::Committed(Receipt {
            commit: applied.commit,
            branch: applied.branch,
            lsn,
            effects: applied.effects,
            derived: DerivedReport::default(),
            stages: Vec::new(),
            affected: 0,
        })
    }
}
