//! The frozen branch heads, bases and row differences used by merge planning.

use std::collections::BTreeSet;

use worth_id::CommitId;

use crate::commit::DbRoot;
use crate::rows::{RowKey, RowSpace};
use crate::Error;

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
