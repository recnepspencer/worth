//! Reconstruction of a projection from authoritative heads, and the check that
//! the journaled reachability deltas agree with it.
//!
//! The cache is derived: reopening maps every projected entity of every live
//! head again, and that rebuild is authoritative. Each journal entry records
//! how many active branches select each head its move changed, so the last
//! journaled count of a head equals the rebuilt count unless a head moved
//! while no projection was installed: a creation recovery completed while the
//! Home opened, or a commit served before installation. Such heads are
//! reported, not refused.
use super::engine::CrossBranchProjectionHeads;
use super::entry;
use std::collections::BTreeMap;
use worth_query_declaration::facade::cross_branch_projection::{
    CrossBranchInvariantRefusal, EntityId, EntityProjectionDelta, WorthCrossBranchProjectionSpec,
};
use worth_relational::facade::history::BranchId;
use worth_runtime_world::facade::{BranchSelection, CompositeCommitIdentity, CrossBranchHeads};

pub(crate) type Selection<P> = BranchSelection<
    <P as WorthCrossBranchProjectionSpec>::Key,
    <P as WorthCrossBranchProjectionSpec>::Contribution,
>;

/// Maps every current row of one head. Reconstructive cost: O(rows).
pub(crate) fn rebuild_selection<P: WorthCrossBranchProjectionSpec>(
    rows: impl IntoIterator<Item = (EntityId, P::Row)>,
) -> Result<Selection<P>, CrossBranchInvariantRefusal> {
    let deltas = rows
        .into_iter()
        .map(|(entity, row)| (entity, EntityProjectionDelta::new(None, Some(row))));
    BranchSelection::default()
        .plan_entity_deltas(deltas, P::map_entity)
        .map(|plan| plan.next)
        .map_err(|_| rebuild_refusal("a rebuilt head repeats an entity"))
}

/// Rebuilds every live head; `heads` lists each live branch reference once.
pub fn rebuild_heads<P: WorthCrossBranchProjectionSpec>(
    heads: impl IntoIterator<Item = (BranchId, CompositeCommitIdentity, Selection<P>)>,
) -> Result<CrossBranchProjectionHeads<P>, CrossBranchInvariantRefusal> {
    CrossBranchHeads::rebuild(heads).map_err(|_| rebuild_refusal("live heads are inconsistent"))
}

/// What checking the journal against the rebuild found.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CrossBranchJournalCheck {
    /// Heads whose last journaled branch count differs from the rebuild.
    pub diverged_heads: usize,
}

/// Checks journaled entries, oldest first, against the rebuilt counts. A
/// malformed entry is refused; a diverged count is counted.
pub fn verify_journal<P: WorthCrossBranchProjectionSpec>(
    heads: &CrossBranchProjectionHeads<P>,
    entries: impl IntoIterator<Item = Vec<u8>>,
) -> Result<CrossBranchJournalCheck, CrossBranchInvariantRefusal> {
    let mut journaled = BTreeMap::new();
    for bytes in entries {
        let heads = entry::decode(&bytes)
            .ok_or_else(|| rebuild_refusal("a journaled reachability entry is malformed"))?;
        for head in heads {
            journaled.insert(head.ordinal, head.after);
        }
    }
    let rebuilt: BTreeMap<u64, usize> = heads
        .reachability()
        .heads()
        .map(|(head, count)| (head.ordinal(), count))
        .collect();
    let diverged_heads = journaled
        .iter()
        .filter(|(ordinal, count)| rebuilt.get(ordinal).copied().unwrap_or(0) != **count)
        .count();
    Ok(CrossBranchJournalCheck { diverged_heads })
}

fn rebuild_refusal(detail: &str) -> CrossBranchInvariantRefusal {
    CrossBranchInvariantRefusal {
        code: "cross_branch_rebuild_refused",
        detail: detail.to_owned(),
    }
}
