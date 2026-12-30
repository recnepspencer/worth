//! One comparison between two holder histories at a fixed address.
use super::{accepted_correspondence, correspondence_step, Correspondence};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_id::{CommitId, EntityId};

/// A holder can be reached through more than one commit. Keep all paths
/// until they converge at the same commit and holder.
#[derive(Default)]
struct HolderWalk {
    pending: Vec<(CommitId, EntityId)>,
    seen: BTreeSet<(CommitId, EntityId)>,
    reached: BTreeSet<EntityId>,
}

impl HolderWalk {
    fn enqueue(&mut self, at: (CommitId, EntityId)) {
        if self.seen.insert(at) {
            self.reached.insert(at.1);
            self.pending.push(at);
        }
    }
}

pub(super) type Point = (CommitId, EntityId);
pub(super) type Pair = (Point, Point);

#[derive(Clone, Copy)]
pub(super) enum Bridge {
    Fresh,
    Certified,
    Unrelated,
}

pub(super) struct Search {
    target: HolderWalk,
    source: HolderWalk,
    required: BTreeSet<Point>,
    prior: Arc<BTreeSet<EntityId>>,
    fresh: bool,
    common: bool,
    reverse: bool,
}

impl Search {
    pub(super) fn new(
        heads: (Option<CommitId>, Option<CommitId>),
        holders: (EntityId, EntityId),
        required: BTreeSet<Point>,
        prior: Arc<BTreeSet<EntityId>>,
        fresh: bool,
    ) -> Self {
        let mut target = HolderWalk::default();
        let mut source = HolderWalk::default();
        if let Some(into) = heads.0 {
            target.enqueue((into, holders.0));
        }
        if let Some(from) = heads.1 {
            source.enqueue((from, holders.1));
        } else {
            source.reached.insert(holders.1);
        }
        Self {
            target,
            source,
            prior,
            fresh: fresh && required.is_empty(),
            required,
            common: false,
            reverse: false,
        }
    }

    pub(super) fn decision(&self) -> Option<Bridge> {
        let exhausted = self.target.pending.is_empty() && self.source.pending.is_empty();
        // Intersection and preservation can only grow. Clearance can be
        // lost on the very last step, even after finding a common partner.
        if !exhausted && !self.prior.is_empty() {
            return None;
        }
        let clear = self.prior.is_disjoint(&self.target.reached)
            && self.prior.is_disjoint(&self.source.reached);
        if self.fresh && clear {
            Some(Bridge::Fresh)
        } else if accepted_correspondence(
            self.common,
            self.required.is_subset(&self.target.seen),
            self.required.is_subset(&self.source.seen),
            clear,
        ) {
            Some(Bridge::Certified)
        } else {
            exhausted.then_some(Bridge::Unrelated)
        }
    }

    pub(super) fn withdrawn_on_source(&self) -> bool {
        !self.prior.is_disjoint(&self.target.reached)
            || self
                .required
                .iter()
                .any(|at| self.target.seen.contains(at) && !self.source.seen.contains(at))
    }

    /// Advance one walk, yielding an older pair if its bridge is still unknown.
    pub(super) fn visit<E>(
        &mut self,
        bridges: &BTreeMap<Pair, Bridge>,
        parents: impl FnOnce(CommitId) -> Result<(Option<Point>, Option<Point>), E>,
    ) -> Result<Option<Pair>, E> {
        let (walk, opposite) = if self.reverse {
            (&mut self.source, &self.target.reached)
        } else {
            (&mut self.target, &self.source.reached)
        };
        self.reverse = !self.reverse;
        let Some((id, kept)) = walk.pending.pop() else {
            return Ok(None);
        };
        let (first, second) = parents(id)?;
        let first_kept = first.is_some_and(|(_, holder)| holder == kept);
        let second_kept = second.is_some_and(|(_, holder)| holder == kept);
        let bridge = match (first, second) {
            (Some(a), Some(b)) if first_kept != second_kept => {
                let pair = (a.min(b), a.max(b));
                if let Some(&known) = bridges.get(&pair) {
                    known
                } else {
                    // Even fresh-looking pairs can reach an earlier holder.
                    // Resume once this pair's own comparison is complete.
                    walk.pending.push((id, kept));
                    return Ok(Some(pair));
                }
            }
            _ => Bridge::Unrelated,
        };
        let step = correspondence_step(Correspondence::Parents {
            first_kept,
            second_kept,
            fresh_pair: matches!(bridge, Bridge::Fresh),
            recursive_certified: matches!(bridge, Bridge::Certified),
            first_common: first.is_some_and(|(_, holder)| opposite.contains(&holder)),
            second_common: second.is_some_and(|(_, holder)| opposite.contains(&holder)),
        });
        if step.second
            && let Some(at) = second
        {
            walk.enqueue(at);
        }
        if step.first
            && let Some(at) = first
        {
            walk.enqueue(at);
        }
        self.common |= step.common;
        Ok(None)
    }
}
