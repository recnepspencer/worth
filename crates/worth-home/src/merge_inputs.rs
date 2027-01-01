//! The frozen branch heads, bases and row differences used by merge planning.

use crate::{Error, Home};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, Weak},
};
use worth_id::{BranchMergePair, CommitId, EntityId};
use worth_merge::ApprovalDigest;
/// How to merge: conflict choices, the plan the caller previewed, who merges — judged by the
/// merge gate whenever named, and required on a shared or protected target — and who approves.
// v2-guard: plain-data
#[derive(Clone, Debug, Default)]
pub struct MergeOptions<'a> {
    /// Bound preparation of a landing, including derived choices and reconciliation.
    pub settlement: Option<(worth_exec::ExecutionBudget, worth_exec::CancellationToken)>,
    pub intent: crate::BranchIntent,
    pub proof: Option<&'a worth_authz::FreshAuthProof>,
    pub resolutions: Resolutions,
    /// Even source-pinned votes cannot move a reviewer's choices to a new target.
    pub reviewed_heads: Option<(CommitId, CommitId)>,
    pub expected: Option<ApprovalDigest>,
    pub actor: Option<EntityId>,
    pub approver: Option<EntityId>,
}

use worth_relational::{
    directory_key, DbRoot, Draft, MergeOutcome, Reader, Resolutions, RowKey, RowRead, RowSpace,
    Scope, SharedCounters,
};

/// What a merge of `from` into `into` reads: the rows of every base, the source's rows, the keys
/// the source wrote since any base, and the keys either side wrote.
pub(super) struct MergeInputs {
    pub(super) heads: (CommitId, CommitId),
    pub(super) base_ids: Vec<CommitId>,
    pub(super) bases: Vec<RowSpace>,
    pub(super) source: RowSpace,
    pub(super) authored: BTreeSet<EntityId>,
    pub(super) source_keys: BTreeSet<RowKey>,
    pub(super) keys: BTreeSet<RowKey>,
}

pub(super) fn merge_inputs(
    root: &DbRoot,
    (into, from): (CommitId, CommitId),
    bases: &[CommitId],
) -> Result<MergeInputs, Error> {
    if bases.is_empty() {
        return Err(Error::Corrupt("unrelated histories"));
    }
    let (mut source_keys, mut target_keys) = (BTreeSet::new(), BTreeSet::new());
    let mut rows = Vec::with_capacity(bases.len());
    for base in bases {
        source_keys.extend(written(root, from, *base)?);
        target_keys.extend(written(root, into, *base)?);
        rows.push(root.commit(*base)?.snapshot.rows.clone());
    }
    let source = root.commit(from)?.snapshot.rows.clone();
    let mut authored = BTreeSet::new();
    // A returning row needs admission unless the target retired this exact value.
    for key in &source_keys {
        let row = key.entity();
        if *key == directory_key(row)
            && source.get(key)?.is_some_and(|atom| !atom.authored())
            && source.witnessed_action(row)?.is_some()
        {
            authored.insert(row);
        }
    }
    if !authored.is_empty() {
        verify_retirements(root, into, &source, &mut authored)?;
    }
    let keys = source_keys.union(&target_keys).copied().collect();
    Ok(MergeInputs {
        heads: (into, from),
        base_ids: bases.to_vec(),
        bases: rows,
        source,
        authored,
        source_keys,
        keys,
    })
}

pub(super) fn witness_departed(
    base: &RowSpace,
    source: &RowSpace,
    landing: Option<&Draft>,
    witnesses: Vec<EntityId>,
) -> Result<bool, Error> {
    for witness in witnesses {
        if source.placement(witness)?.is_none()
            && base.placement(witness)?.is_some()
            && match landing {
                Some(draft) => draft.peek(&directory_key(witness))?.is_none(),
                None => true,
            }
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Only the target's own most recent retirement can justify a silent
/// restoration. A merge's second parent need never have landed its rows.
pub(crate) fn verify_retirements(
    root: &DbRoot,
    head: CommitId,
    source: &RowSpace,
    unverified: &mut BTreeSet<EntityId>,
) -> Result<(), Error> {
    let mut node = root.commit(head)?;
    let mut pending = unverified.clone();
    // Unresolved rows still require admission when the budget runs out.
    for _ in 0..root.graph.limits.history_visits {
        let Some(&id) = node.parents.first() else {
            break;
        };
        let parent = root.commit(id)?;
        for write in node.writes.load()?.iter() {
            let row = write.key.entity();
            if write.key != directory_key(row) || !pending.remove(&row) {
                continue;
            }
            let prior = &parent.snapshot.rows;
            if write.phase != worth_relational::AUTHORED
                && node.snapshot.rows.placement(row)?.is_none()
                && let Some((_, witnesses)) = prior.witnessed_action(row)?
                && witness_departed(prior, &node.snapshot.rows, None, witnesses)?
                && same_dependent(prior, source, row)?
            {
                unverified.remove(&row);
            }
        }
        if pending.is_empty() {
            break;
        }
        node = parent;
    }
    Ok(())
}

fn same_dependent(prior: &RowSpace, source: &RowSpace, row: EntityId) -> Result<bool, Error> {
    let Some(at) = prior.placement(row)? else {
        return Ok(false);
    };
    if prior.row(&directory_key(row))? != source.row(&directory_key(row))?
        || prior.witnessed_action(row)? != source.witnessed_action(row)?
    {
        return Ok(false);
    }
    let range = RowKey::entity_range(Scope::Branch, at.cluster, row);
    let bundle = |rows: &RowSpace| -> Result<_, Error> {
        let mut cells = Vec::new();
        rows.scan(&range, |key, atom| cells.push((*key, atom.cell().clone())))?;
        Ok(cells)
    };
    Ok(bundle(prior)? == bundle(source)?)
}

/// Every key whose row differs from `below` to `head`: what `head`'s side
/// wrote since `below`, by diffing the two commits' row trees.
pub(super) fn written(
    root: &DbRoot,
    head: CommitId,
    below: CommitId,
) -> Result<BTreeSet<RowKey>, Error> {
    let (head, below) = (root.commit(head)?, root.commit(below)?);
    let mut keys = BTreeSet::new();
    below.snapshot.rows.diff(&head.snapshot.rows, |row| {
        keys.insert(row.key);
        Ok(())
    })?;
    Ok(keys)
}

/// Only the structural decisions. In particular no draft, view, pin,
/// disclosure verdict, unique claim, gate decision or settled output.
#[derive(Clone)]
pub(super) struct Decisions {
    pub(super) rows: MergeOutcome,
    pub(super) counters: SharedCounters,
}

pub(super) enum Planning<'a> {
    Replay {
        selected: CommitId,
        cleanup: BTreeSet<RowKey>,
    },
    Compute,
    Capture(&'a mut Option<Decisions>),
    Reuse(Box<Decisions>),
}
#[derive(Default)]
pub(super) struct PreviewSlot(Mutex<Option<Preview>>);

struct Preview {
    root: Weak<DbRoot>,
    pair: BranchMergePair,
    reader: Option<Reader>,
    digest: ApprovalDigest,
    resolutions: Resolutions,
    blind: BTreeSet<RowKey>,
    authored: BTreeSet<EntityId>,
    source_keys: BTreeSet<RowKey>,
    keys: BTreeSet<RowKey>,
    decisions: Box<Decisions>,
}
impl PreviewSlot {
    pub(super) fn remember(
        &self,
        root: &Arc<DbRoot>,
        pair: BranchMergePair,
        reader: Option<Reader>,
        plan: (ApprovalDigest, &Resolutions),
        inputs: &MergeInputs,
        blind: BTreeSet<RowKey>,
        decisions: Decisions,
    ) {
        let preview = Preview {
            root: Arc::downgrade(root),
            pair,
            reader,
            digest: plan.0,
            resolutions: plan.1.clone(),
            blind,
            authored: inputs.authored.clone(),
            source_keys: inputs.source_keys.clone(),
            keys: inputs.keys.clone(),
            decisions: Box::new(decisions),
        };
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some(preview);
        }
    }
}
impl Home {
    /// The digest was just recomputed from this home's heads, bases and resolutions. Require the
    /// identical published root as well: even a Home-only policy, grant or review save
    /// invalidates the handoff. Never hold a publication lock while computing the merge.
    pub(super) fn landing_inputs(
        &self,
        root: &Arc<DbRoot>,
        pair: BranchMergePair,
        heads: (CommitId, CommitId),
        bases: &[CommitId],
        options: &MergeOptions,
    ) -> Result<(MergeInputs, Option<(BTreeSet<RowKey>, Box<Decisions>)>), Error> {
        let take = || {
            let mut slot = self.shared.lanes.preview.0.lock().ok()?;
            let p = slot.as_ref()?;
            if p.root.strong_count() == 0 {
                // No landing can ever match this publication again.
                *slot = None;
                return None;
            }
            let digest = options.expected?;
            let published = self.shared.published.read().ok()?;
            if !Arc::ptr_eq(&published, root) {
                return None;
            }
            if p.pair != pair
                || p.reader != options.actor.map(Reader::new)
                || p.digest != digest
                || !p.root.ptr_eq(&Arc::downgrade(root))
                || p.resolutions != options.resolutions
            {
                return None;
            }
            slot.take()
        };
        let Some(p) = take() else {
            return Ok((merge_inputs(root, heads, bases)?, None));
        };
        let inputs = MergeInputs {
            heads,
            base_ids: bases.to_vec(),
            bases: bases
                .iter()
                .map(|id| Ok(root.commit(*id)?.snapshot.rows.clone()))
                .collect::<Result<_, Error>>()?,
            source: root.commit(heads.1)?.snapshot.rows.clone(),
            authored: p.authored,
            source_keys: p.source_keys,
            keys: p.keys,
        };
        Ok((inputs, Some((p.blind, p.decisions))))
    }
}
