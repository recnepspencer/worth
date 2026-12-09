//! Applying a delta: delete-and-rederive for dropped edges, then incremental
//! closure over fresh ones.

use std::collections::BTreeSet;

use worth_id::EntityId;
use worth_ptree::Edit;

use super::delta::{ClosureDelta, ClosureUpdate, EdgePlan};
use super::index::{ClosureIndex, Pair};
use crate::Error;

impl ClosureIndex {
    /// Applies `delta` and returns what it did.
    ///
    /// Removing an edge more often than it is present refuses the whole delta
    /// before anything changes. Otherwise the result equals
    /// [`ClosureIndex::from_edges`] over the resulting edges, pair for pair.
    pub fn apply(&mut self, delta: &ClosureDelta) -> Result<ClosureUpdate, Error> {
        let plan = EdgePlan::of(&self.edges, delta)?;
        let affected = self.sources_through(&plan.dropped);
        let mut update = ClosureUpdate {
            dropped_edges: plan.dropped.len(),
            fresh_edges: plan.fresh.len(),
            rederived_sources: 0,
            rebuilt: false,
        };
        let Ok(edges) = self.edges.edit_batch(plan.retained_edits());
        self.edges = edges;
        if affected.len() > self.rederive_budget {
            let Ok(edges) = self.edges.edit_batch(plan.fresh_edits());
            self.edges = edges;
            self.rebuild();
            update.rebuilt = true;
            return Ok(update);
        }
        for &source in &affected {
            self.rederive(source);
        }
        update.rederived_sources = affected.len();
        for &((from, to), count) in &plan.fresh {
            let Ok(edges) = self.edges.insert((from, to), count);
            self.edges = edges;
            self.close_over_edge(from, to);
        }
        self.debug_assert_structure();
        Ok(update)
    }

    /// Every source whose reach may have run through one of `dropped`: the
    /// edge's tail and everything that reached it. Sources outside this set
    /// reach exactly what they reached before.
    fn sources_through(&self, dropped: &[Pair]) -> BTreeSet<EntityId> {
        let mut sources = BTreeSet::new();
        for &(from, _) in dropped {
            if sources.insert(from) {
                sources.extend(self.reaching(from));
            }
        }
        sources
    }

    /// Replaces `source`'s closure row with a fresh walk of the edges.
    fn rederive(&mut self, source: EntityId) {
        let now: BTreeSet<EntityId> = self.descendants(source);
        let before: BTreeSet<EntityId> = self.reachable_from(source).collect();
        let lost = before.difference(&now).map(|&target| (target, false));
        let gained = now.difference(&before).map(|&target| (target, true));
        let changes: Vec<(EntityId, bool)> = lost.chain(gained).collect();
        let forward = changes
            .iter()
            .map(|&(target, present)| edit((source, target), present));
        let backward = changes
            .iter()
            .map(|&(target, present)| edit((target, source), present));
        let Ok(forward) = self.forward.edit_batch(forward);
        let Ok(backward) = self.backward.edit_batch(backward);
        (self.forward, self.backward) = (forward, backward);
    }

    /// Closes the index over a new edge `from -> to`: everything reaching
    /// `from` (and `from`) now reaches everything `to` reaches (and `to`).
    fn close_over_edge(&mut self, from: EntityId, to: EntityId) {
        // A source already reaching `to` already reaches everything `to`
        // reaches, so it gains nothing.
        let sources: Vec<EntityId> = std::iter::once(from)
            .chain(self.reaching(from))
            .filter(|&source| !self.reaches(source, to))
            .collect();
        if sources.is_empty() {
            return;
        }
        let targets: Vec<EntityId> = std::iter::once(to).chain(self.reachable_from(to)).collect();
        let pairs = || {
            sources
                .iter()
                .flat_map(|&source| targets.iter().map(move |&target| (source, target)))
        };
        let Ok(forward) = self
            .forward
            .edit_batch(pairs().map(|pair| Edit::Put(pair, ())));
        let Ok(backward) = self
            .backward
            .edit_batch(pairs().map(|(source, target)| Edit::Put((target, source), ())));
        (self.forward, self.backward) = (forward, backward);
    }
}

fn edit(pair: Pair, present: bool) -> Edit<Pair, ()> {
    if present {
        Edit::Put(pair, ())
    } else {
        Edit::Remove(pair)
    }
}
