//! Reconstruction of a projection from authoritative heads, and the check that
//! the journaled reachability deltas agree with it.
//!
//! The cache is derived: reopening maps every projected entity of every live
//! head again. Each journal entry records the complete count after its head
//! move, so the last journaled count of a key must equal the rebuilt count.
use super::engine::CrossBranchProjectionHeads;
use super::entry;
use std::collections::HashMap;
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

/// Checks journaled entries, oldest first, against the rebuilt counts.
pub fn verify_journal<P: WorthCrossBranchProjectionSpec>(
    heads: &CrossBranchProjectionHeads<P>,
    entries: impl IntoIterator<Item = Vec<u8>>,
) -> Result<(), CrossBranchInvariantRefusal> {
    let mut journaled = HashMap::new();
    for bytes in entries {
        let changes = entry::decode::<P::Key>(&bytes)
            .ok_or_else(|| rebuild_refusal("a journaled reachability entry is malformed"))?;
        for change in changes {
            journaled.insert(change.key, change.after);
        }
    }
    let reachability = heads.reachability();
    match journaled
        .iter()
        .find(|(key, count)| reachability.referenced_by(key) != **count)
    {
        Some((key, count)) => Err(CrossBranchInvariantRefusal {
            code: "cross_branch_cache_diverged",
            detail: format!(
                "key {key:?}: journaled {count}, rebuilt {}",
                reachability.referenced_by(key)
            ),
        }),
        None => Ok(()),
    }
}

fn rebuild_refusal(detail: &str) -> CrossBranchInvariantRefusal {
    CrossBranchInvariantRefusal {
        code: "cross_branch_rebuild_refused",
        detail: detail.to_owned(),
    }
}
