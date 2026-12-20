//! The frozen branch heads, bases and row differences used by merge planning.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, Weak};

use worth_id::{BranchId, CommitId};
use worth_merge::ApprovalDigest;

use super::Home;
use worth_id::EntityId;
/// How to merge: conflict choices, the plan the caller previewed, who
/// merges — judged by the merge gate whenever named, and required on a
/// shared or protected target — and who approves.
// v2-guard: plain-data
#[derive(Clone, Debug, Default)]
pub struct MergeOptions<'a> {
    pub intent: crate::BranchIntent,
    pub proof: Option<&'a worth_authz::FreshAuthProof>,
    pub resolutions: Resolutions,
    /// Even source-pinned votes cannot move a reviewer's choices to a new target.
    pub reviewed_heads: Option<(CommitId, CommitId)>,
    pub expected: Option<ApprovalDigest>,
    pub actor: Option<EntityId>,
    pub approver: Option<EntityId>,
}

use crate::Error;
use worth_relational::DbRoot;
use worth_relational::Reader;
use worth_relational::{MergeOutcome, Resolutions, SharedCounters};
use worth_relational::{RowKey, RowSpace};

/// What a merge of `from` into `into` reads: the rows of every base, the
/// source's rows, the keys the source wrote since any base, and the keys
/// either side wrote.
pub(super) struct MergeInputs {
    pub(super) heads: (CommitId, CommitId),
    pub(super) base_ids: Vec<CommitId>,
    pub(super) bases: Vec<RowSpace>,
    pub(super) source: RowSpace,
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
    let keys = source_keys.union(&target_keys).copied().collect();
    Ok(MergeInputs {
        heads: (into, from),
        base_ids: bases.to_vec(),
        bases: rows,
        source: root.commit(from)?.snapshot.rows.clone(),
        source_keys,
        keys,
    })
}

/// Every key whose row differs from `below` to `head`: what `head`'s side
/// wrote since `below`, by diffing the two commits' row trees.
pub(super) fn written(
    root: &DbRoot,
    head: CommitId,
    below: CommitId,
) -> Result<BTreeSet<RowKey>, Error> {
    let (head, below) = (root.commit(head)?, root.commit(below)?);
    Ok(
        (below.snapshot.rows.diff(&head.snapshot.rows)?.0.into_iter())
            .map(|row| row.key)
            .collect(),
    )
}

/// Only the structural decisions. In particular no draft, view, pin,
/// disclosure verdict, unique claim, gate decision or settled output.
#[derive(Clone)]
pub(super) struct Decisions {
    pub(super) rows: MergeOutcome,
    pub(super) counters: SharedCounters,
}

pub(super) enum Planning<'a> {
    Compute,
    Capture(&'a mut Option<Decisions>),
    Reuse(Box<Decisions>),
}

#[derive(Default)]
pub(super) struct PreviewSlot(Mutex<Option<Preview>>);

struct Preview {
    root: Weak<DbRoot>,
    pair: (BranchId, BranchId),
    reader: Option<Reader>,
    digest: ApprovalDigest,
    resolutions: Resolutions,
    blind: BTreeSet<RowKey>,
    source_keys: BTreeSet<RowKey>,
    keys: BTreeSet<RowKey>,
    decisions: Box<Decisions>,
}

impl PreviewSlot {
    pub(super) fn remember(
        &self,
        root: &Arc<DbRoot>,
        pair: (BranchId, BranchId),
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
    /// The digest was just recomputed from this home's heads, bases and
    /// resolutions. Require the identical published root as well: even a
    /// Home-only policy, grant or review save invalidates the handoff.
    /// Never hold a publication lock while computing the merge.
    pub(super) fn landing_inputs(
        &self,
        root: &Arc<DbRoot>,
        pair: (BranchId, BranchId),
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
            source_keys: p.source_keys,
            keys: p.keys,
        };
        Ok((inputs, Some((p.blind, p.decisions))))
    }
}
