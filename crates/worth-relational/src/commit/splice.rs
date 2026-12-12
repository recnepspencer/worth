//! Splicing a staged delta onto a root. Staging did everything that reads
//! branch state — the new head, its rows, indexes and derived graph, the
//! moved references; a splice only inserts those values and writes the
//! delta's home rows at its log position. So one staged delta splices onto
//! the writer's root under the home lane, onto the root readers see once
//! the delta may be shown, and onto a checkpoint's cold root, with the same
//! result on each.

use std::sync::Arc;

use worth_id::{usize_to_u64, BranchId, CommitId, HomeIncarnation};

use super::apply::{changes_of, LogPosition};
use super::root::DbRoot;
use crate::constraints::drop_plane;
use crate::derived::BranchDerived;
use crate::effects::{effect_key, EffectIntent, EffectRecord, EffectState, AUDIT_DESTINATION};
use crate::git::{Attribution, BranchRef, CommitKind, CommitNode, Snapshot};
use crate::pages::Spilled;
use crate::rows::{KeyedReceiptRow, LoggedWrite, RowChange, SystemCluster, AUTHORED};
use crate::schema::InvariantSetDigest;
use crate::Error;

/// A commit node staged before its log position is known: the position
/// gives it its arrival ordinal and its effects' ids.
pub(crate) struct StagedNode {
    pub(crate) id: CommitId,
    pub(crate) parents: Vec<CommitId>,
    pub(crate) generation: u64,
    pub(crate) branch: BranchId,
    pub(crate) clock: u64,
    pub(crate) kind: CommitKind,
    pub(crate) undo_group: u64,
    pub(crate) writes: Spilled<Vec<LoggedWrite>>,
    pub(crate) snapshot: Snapshot,
    pub(crate) reconciled: InvariantSetDigest,
    pub(crate) relation_epoch: CommitId,
    pub(crate) meta: Attribution,
}

/// A commit node to retain: staged, or built by the first splice.
pub(crate) enum Node {
    Staged(Box<StagedNode>),
    Built(Arc<CommitNode>),
}

/// One insertion a splice makes, in order.
pub(crate) enum Step {
    /// Writes home rows and enqueues effects, stamped with the position;
    /// a later [`Step::Graph`] records the effects' ids.
    Home {
        writes: Vec<LoggedWrite>,
        effects: Vec<EffectIntent>,
        origin: (BranchId, u64),
    },
    /// Drops `branch`'s security plane as the home rows hold it then.
    DropPlane(BranchId),
    Graph(Node),
    Ref(BranchId, Option<BranchRef>),
    Derived(BranchId, Option<BranchDerived>),
    Fork(BranchId, BranchId, (u64, u64)),
    Incarnation(HomeIncarnation),
}

/// A delta staged against the branch state it moves.
pub(crate) struct Staged {
    pub(crate) steps: Vec<Step>,
    pub(crate) commit: Option<CommitId>,
    pub(crate) branch: Option<BranchId>,
    /// Undo/redo resets volatile state when this delta becomes visible.
    pub(crate) rewind: Option<BranchId>,
    /// The branch rows the delta changes, for live subscribers.
    pub(crate) changes: Vec<RowChange>,
    /// Every published branch whose lane the delta needs. Opening a new
    /// incarnation retires abandoned gestures before any lane is available.
    pub(crate) footprint: Vec<BranchId>,
}

impl Staged {
    /// Stage the proposal receipt alongside the target movement. Both lanes
    /// are held, and recovery repeats this step from the same WAL delta.
    pub(super) fn consume_rollback(
        &mut self,
        base: &DbRoot,
        target: &crate::git::BranchRef,
        source: worth_id::BranchId,
        landed: worth_id::CommitId,
        digest: Option<[u8; 32]>,
    ) -> Result<(), Error> {
        let mut proposal = *base.reference(source)?;
        self.footprint.push(source);
        if proposal.rollback.is_some() != digest.is_some() {
            return Err(Error::MergePlanChanged);
        }
        if let (Some(mut undo), Some(digest)) = (proposal.rollback, digest) {
            undo.ready(target, &proposal)?;
            undo.state = crate::git::RollbackState::Consumed(
                landed,
                worth_merge::MergePlanDigest::from_bytes(digest),
            );
            proposal.rollback = Some(undo);
            self.steps.push(Step::Ref(source, Some(proposal)));
        }
        Ok(())
    }

    /// Whether the delta changes home rows or the home's incarnation: such
    /// deltas are shown in log order.
    pub(crate) fn touches_home(&self) -> bool {
        self.steps.iter().any(|step| match step {
            Step::Home {
                writes, effects, ..
            } => !writes.is_empty() || !effects.is_empty(),
            Step::DropPlane(_) | Step::Incarnation(_) | Step::Fork(..) => true,
            Step::Graph(_) | Step::Ref(..) | Step::Derived(..) => false,
        })
    }

    /// Only the new reference gains authority when a grant basis is shared.
    pub(crate) fn forked_branch(&self) -> Option<BranchId> {
        self.steps.iter().find_map(|step| {
            if let Step::Fork(_, branch, _) = step {
                Some(*branch)
            } else {
                None
            }
        })
    }

    /// Whether the delta adds or removes a branch, or allocates a branch
    /// id: a delta decided before it may have read a stale branch set.
    pub(crate) fn moves_branch_set(&self) -> bool {
        self.steps.iter().any(|step| match step {
            Step::Ref(_, None) | Step::Fork(..) => true,
            Step::Home { .. }
            | Step::DropPlane(_)
            | Step::Graph(_)
            | Step::Ref(_, Some(_))
            | Step::Derived(..)
            | Step::Incarnation(_) => false,
        })
    }

    /// Whether the delta moves a branch's rule-set stamp, adds a branch or
    /// removes one, or writes a home grant, so the fleet's reconciliation
    /// may have changed.
    pub(crate) fn moves_reconciliation(&self, before: &DbRoot) -> bool {
        // A new branch inherits its source's reconciliation stamp. It
        // cannot change whether every branch is reconciled.
        if self.forked_branch().is_some() {
            return false;
        }
        self.steps.iter().any(|step| match step {
            Step::Ref(branch, after) => {
                before.branches.get(branch).map(|found| found.reconciled)
                    != after.map(|found| found.reconciled)
            }
            // A revoked grant may leave the home naming no co-disclosed row.
            Step::Home { writes, .. } => {
                (writes.iter()).any(|write| write.key.cluster() == SystemCluster::HomeGrants.id())
            }
            Step::DropPlane(_)
            | Step::Graph(_)
            | Step::Derived(..)
            | Step::Fork(..)
            | Step::Incarnation(_) => false,
        })
    }
}

/// The ids of the effects a delta at `at` enqueues.
fn effect_ids(staged: &Staged, at: LogPosition) -> Vec<u64> {
    let count = staged
        .steps
        .iter()
        .map(|step| match step {
            Step::Home { effects, .. } => effects.len(),
            Step::DropPlane(_)
            | Step::Graph(_)
            | Step::Ref(..)
            | Step::Derived(..)
            | Step::Fork(..)
            | Step::Incarnation(_) => 0,
        })
        .sum::<usize>();
    (0..usize_to_u64(count))
        .map(|ordinal| (at.lsn << 16) | ordinal)
        .collect()
}

/// Splices `staged` onto `root` at `at`, building its commit node with the
/// ordinal `root` gives it. Answers the ids of the effects it enqueued.
pub(crate) fn splice(
    root: &mut DbRoot,
    staged: &mut Staged,
    at: LogPosition,
) -> Result<Vec<u64>, Error> {
    let ids = effect_ids(staged, at);
    for step in &mut staged.steps {
        if let Step::Graph(node @ Node::Staged(_)) = step
            && let Node::Staged(parts) = node
        {
            *node = Node::Built(Arc::new(build(root, parts, &ids)?));
        }
    }
    resplice(root, staged, at)
}

/// Splices a delta [`splice`] already built onto another root: the root
/// readers see, or a checkpoint's cold root.
pub(crate) fn resplice(
    root: &mut DbRoot,
    staged: &Staged,
    at: LogPosition,
) -> Result<Vec<u64>, Error> {
    let mut ids = Vec::new();
    for step in &staged.steps {
        match step {
            Step::Home {
                writes,
                effects,
                origin,
            } => ids = apply_home(root, writes, effects, *origin, at)?,
            Step::DropPlane(branch) => {
                let mut plane = drop_plane(&root.home_rows, *branch)?;
                if root.reference(*branch)?.gesture_of.is_none() {
                    crate::effects::dispose(&root.home_rows, *branch, &mut plane)?;
                }
                apply_home(root, &plane, &[], (*branch, 0), at)?;
            }
            Step::Graph(Node::Built(node)) => {
                root.graph.insert_shared(node.clone())?;
            }
            Step::Graph(Node::Staged(_)) => {
                return Err(Error::Corrupt("a commit was respliced before it was built"))
            }
            Step::Ref(branch, Some(reference)) => {
                root.branches.insert(*branch, *reference);
            }
            Step::Ref(branch, None) => {
                root.branches.remove(branch);
                root.home_rows.drop_grants(*branch);
            }
            Step::Derived(branch, Some(entry)) => {
                let mut slot = crate::derived::DerivedHeads::default();
                slot.put(*branch, Some(entry.clone()));
                root.derived.insert(*branch, slot);
            }
            Step::Derived(branch, None) => root.derived.remove(branch),
            Step::Fork(from, branch, ceiling) => {
                root.next_branch = root.next_branch.max(branch.get() + 1);
                root.home_rows
                    .fork_grants(*from, *branch, *ceiling, at.stamp)?;
            }
            Step::Incarnation(incarnation) => root.incarnation = *incarnation,
        }
    }
    Ok(ids)
}

fn build(root: &DbRoot, staged: &StagedNode, effects: &[u64]) -> Result<CommitNode, Error> {
    Ok(CommitNode {
        id: staged.id,
        ordinal: root.graph.next_ordinal()?,
        parents: staged.parents.clone(),
        generation: staged.generation,
        branch: staged.branch,
        clock: staged.clock,
        kind: staged.kind,
        undo_group: staged.undo_group,
        writes: staged.writes.clone(),
        effects: effects.to_vec(),
        snapshot: staged.snapshot.clone(),
        reconciled: staged.reconciled,
        relation_epoch: staged.relation_epoch,
        meta: staged.meta.clone(),
    })
}

/// Writes home rows and enqueues effects, stamped with the delta's position.
fn apply_home(
    root: &mut DbRoot,
    writes: &[LoggedWrite],
    effects: &[EffectIntent],
    origin: (BranchId, u64),
    at: LogPosition,
) -> Result<Vec<u64>, Error> {
    let ids: Vec<u64> = (0..usize_to_u64(effects.len()))
        .map(|ordinal| (at.lsn << 16) | ordinal)
        .collect();
    // A keyed run's receipt records the ledger ids its commit's effects
    // take here, in the same delta, so a replay names exactly them.
    let writes = KeyedReceiptRow::recording(writes, &ids)?;
    let mut changes = changes_of(&root.home_rows, &writes)?;
    for (id, intent) in ids.iter().zip(effects) {
        let record = EffectRecord {
            id: *id,
            intent: intent.clone(),
            origin: origin.0,
            origin_clock: origin.1,
            origin_incarnation: root
                .branches
                .get(&origin.0)
                .map_or(root.incarnation, |reference| reference.incarnation),
            // An audit is delivered by landing; nothing dispatches it.
            state: match intent.destination == AUDIT_DESTINATION {
                true => EffectState::Completed,
                false => EffectState::Pending,
            },
            claims: 0,
            dispatchable: root.reference(origin.0)?.is_live()
                && intent.destination != AUDIT_DESTINATION,
        };
        changes.push(RowChange {
            key: effect_key(*id),
            before: None,
            after: Some(record.cell()),
            phase: AUTHORED,
        });
    }
    changes.sort_by_key(|change| change.key);
    root.home_rows.apply(&changes, at.stamp)?;
    root.membership = root.membership.advanced(&changes)?;
    root.authority = root.authority.advanced(&changes, at.stamp)?;
    Ok(ids)
}
