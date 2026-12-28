//! Splicing a staged delta onto a root. Staging did everything that reads branch state — the new
//! head, its rows, indexes and derived graph, the moved references; a splice only inserts those
//! values and writes the delta's home rows at its log position. So one staged delta splices onto
//! the writer's root under the home lane, onto the root readers see once the delta may be shown,
//! and onto a checkpoint's cold root, with the same result on each.

use super::{
    apply::{changes_of, LogPosition},
    root::DbRoot,
};
use crate::{
    constraints::drop_plane,
    derived::BranchDerived,
    effects::{effect_key, EffectIntent, EffectState, AUDIT_DESTINATION},
    git::{Attribution, BranchRef, CommitKind, CommitNode, Snapshot},
    pages::Spilled,
    rows::{
        CommitWrite, KeyedReceiptRow, LoggedWrite, RowChange, RowKey, SystemCluster, AUTHORED,
        KEYED_RECORD_TABLE,
    },
    schema::InvariantSetDigest,
    Error,
};
use std::sync::Arc;
use worth_id::{usize_to_u64, BranchId, CommitId, HomeIncarnation};

/// A commit node staged before its log position is known: the position
/// gives it its arrival ordinal and its effects' ids.
pub struct StagedNode {
    pub(crate) id: CommitId,
    pub(crate) parents: Vec<CommitId>,
    pub(crate) generation: u64,
    pub(crate) branch: BranchId,
    pub(crate) clock: u64,
    pub(crate) kind: CommitKind,
    pub(crate) undo_group: u64,
    pub(crate) writes: Spilled<Vec<CommitWrite>>,
    pub(crate) derived_delta: Option<Spilled<crate::derived::DerivedDelta>>,
    pub(crate) snapshot: Snapshot,
    pub(crate) reconciled: InvariantSetDigest,
    pub(crate) relation_epoch: CommitId,
    pub(crate) meta: Attribution,
}

/// A commit node to retain: staged, or built by the first splice.
pub enum Node {
    Staged(Box<StagedNode>),
    Built(Arc<CommitNode>),
    Retain(Arc<CommitNode>),
}

/// One insertion a splice makes, in order.
pub enum Step {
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
    Fork(
        worth_id::BranchTransition,
        crate::constraints::ForkGrantCeiling,
    ),
    Incarnation(HomeIncarnation),
}

/// A delta staged against the branch state it moves.
// v2-guard: plain-data
pub struct Staged {
    pub steps: Vec<Step>,
    pub commit: Option<CommitId>,
    pub branch: Option<BranchId>,
    /// Undo/redo resets volatile state when this delta becomes visible.
    pub rewind: Option<BranchId>,
    /// The branch rows the delta changes, for live subscribers.
    pub changes: Vec<RowChange>,
    /// Every published branch whose lane the delta needs. Opening a new
    /// incarnation retires abandoned gestures before any lane is available.
    pub footprint: Vec<BranchId>,
}

impl Staged {
    pub(super) fn new() -> Self {
        Self {
            steps: Vec::new(),
            commit: None,
            branch: None,
            rewind: None,
            changes: Vec::new(),
            footprint: Vec::new(),
        }
    }
    /// Whether the delta changes home rows or the home's incarnation: such
    /// deltas are shown in log order.
    pub fn touches_home(&self) -> bool {
        self.steps.iter().any(|step| match step {
            Step::Home {
                writes, effects, ..
            } => !writes.is_empty() || !effects.is_empty(),
            Step::DropPlane(_) | Step::Incarnation(_) | Step::Fork(..) => true,
            Step::Graph(_) | Step::Ref(..) | Step::Derived(..) => false,
        })
    }
    /// Where the keyed home records the delta writes or deletes are stored.
    pub fn home_records(&self) -> impl Iterator<Item = RowKey> + '_ {
        (self.steps.iter())
            .filter_map(|step| match step {
                Step::Home { writes, .. } => Some(writes),
                Step::DropPlane(_)
                | Step::Graph(_)
                | Step::Ref(..)
                | Step::Derived(..)
                | Step::Fork(..)
                | Step::Incarnation(_) => None,
            })
            .flatten()
            .map(|write| write.key)
            .filter(|key| {
                key.cluster() == SystemCluster::Records.id()
                    && key.entity().table() == KEYED_RECORD_TABLE
            })
    }
    pub fn opened(&self) -> impl Iterator<Item = BranchId> + Clone + '_ {
        self.steps.iter().filter_map(|step| {
            if let Step::Fork(worth_id::BranchTransition { branch, .. }, _) = step {
                Some(*branch)
            } else {
                None
            }
        })
    }
    pub fn installs_plane(&self, key: RowKey) -> bool {
        self.opened().any(|branch| {
            key == crate::constraints::protection_key(branch)
                || key == crate::constraints::approval_groups_key(branch)
        })
    }
    pub(super) fn current(&self, base: &DbRoot, branch: BranchId) -> Result<BranchRef, Error> {
        for step in self.steps.iter().rev() {
            if let Step::Ref(id, reference) = step
                && *id == branch
            {
                return reference.ok_or(Error::UnknownBranch(branch));
            }
        }
        base.reference(branch).copied()
    }
    /// Whether the delta adds or removes a branch, or allocates a branch
    /// id: a delta decided before it may have read a stale branch set.
    pub fn moves_branch_set(&self) -> bool {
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
    /// Whether the delta moves a branch's rule-set stamp, adds a branch or removes one, or
    /// writes a home grant, so the fleet's reconciliation may have changed.
    pub fn moves_reconciliation(&self, before: &DbRoot) -> bool {
        // A new branch inherits its source's reconciliation stamp and its
        // grants. It cannot change whether every branch is reconciled.

        self.steps.iter().any(|step| match step {
            Step::Ref(branch, after) => {
                before.branches.contains_key(branch)
                    && before.branches.get(branch).map(|found| found.reconciled)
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

/// The ledger id of one effect at its commit position.
pub(super) fn effect_id(lsn: u64, ordinal: u64) -> u64 {
    (lsn << 16) | ordinal
}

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
        .map(|ordinal| effect_id(at.lsn, ordinal))
        .collect()
}

/// Splices `staged` onto `root` at `at`, building its commit node with the
/// ordinal `root` gives it. Answers the ids of the effects it enqueued.
pub fn splice(root: &mut DbRoot, staged: &mut Staged, at: LogPosition) -> Result<Vec<u64>, Error> {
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
pub fn resplice(root: &mut DbRoot, staged: &Staged, at: LogPosition) -> Result<Vec<u64>, Error> {
    let mut nodes = staged.steps.iter().filter_map(|step| {
        if let Step::Graph(Node::Built(n)) = step {
            Some(n.as_ref())
        } else {
            None
        }
    });
    let node = nodes.next();
    if nodes.next().is_some() {
        return Err(Error::Corrupt("multiple published commits"));
    }
    let mut ids = Vec::new();
    for step in &staged.steps {
        match step {
            Step::Home {
                writes,
                effects,
                origin,
            } => ids = apply_home(root, writes, effects, *origin, at, node)?,
            Step::DropPlane(branch) => {
                let mut plane = drop_plane(&root.home_rows, *branch)?;
                if root.reference(*branch)?.gesture_of.is_none() {
                    crate::effects::dispose(&root.home_rows, *branch, &mut plane)?;
                }
                apply_home(root, &plane, &[], (*branch, 0), at, None)?;
            }
            Step::Graph(Node::Retain(node)) => {
                root.graph.by_ordinal = root.graph.by_ordinal.insert(node.ordinal, node.clone())?;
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
            Step::Fork(worth_id::BranchTransition { from, branch }, ceiling) => {
                root.next_branch = root.next_branch.max(branch.get() + 1);
                root.home_rows
                    .fork_grants(*from, *branch, ceiling.kept(), at.stamp)?;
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
        derived_delta: staged.derived_delta.clone(),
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
    node: Option<&CommitNode>,
) -> Result<Vec<u64>, Error> {
    let ids: Vec<u64> = (0..usize_to_u64(effects.len()))
        .map(|ordinal| effect_id(at.lsn, ordinal))
        .collect();
    // A keyed run's receipt records the ledger ids its commit's effects
    // take here, in the same delta, so a replay names exactly them.
    let signed = if let Some(n) = node
        && let Some(meta) = n.meta.account()
        && let Some(action) = &meta.signed
    {
        let nonce = crate::constraints::action_nonce_key(action.digest);
        if n.branch != origin.0
            || n.parents.len() != 2
            || n.kind != CommitKind::Merge
            || !writes.iter().any(|w| w.key == nonce && w.after.is_some())
        {
            return Err(Error::Corrupt("signed merge"));
        }
        Some((action, meta.actor, n.id))
    } else {
        None
    };
    let writes = KeyedReceiptRow::recording(writes, &ids, signed)?;
    let mut changes = changes_of(&root.home_rows, &writes)?;
    for (id, intent) in ids.iter().zip(effects) {
        let record = crate::EffectRecord {
            progress: crate::rows::EffectProgress::default(),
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
            dispatchable: root.reference(origin.0)?.dispatches()
                && intent.destination != AUDIT_DESTINATION,
        };
        changes.push(RowChange {
            key: effect_key(*id),
            before: None,
            after: Some(record.cell()),
            phase: AUTHORED,
        });
    }
    crate::constraints::declare_scopes(&root.home_rows, &mut changes)?;
    changes.sort_by_key(|change| change.key);
    for change in &mut changes {
        if root.pages.reads_blobs()
            && change.key.cluster() == crate::rows::SystemCluster::Memo.id()
            && let Some(cold) = change
                .after
                .as_ref()
                .and_then(crate::rows::StoredCell::released)
        {
            change.after = Some(cold);
        }
    }
    root.home_rows.apply(&changes, at.stamp)?;
    root.membership = root.membership.advanced(&changes)?;
    root.authority = root.authority.advanced(&changes, at.stamp)?;
    Ok(ids)
}

/// The branches `footprint` names, ascending and once each.
pub fn lanes_of(footprint: &[BranchId]) -> Vec<BranchId> {
    footprint
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}
