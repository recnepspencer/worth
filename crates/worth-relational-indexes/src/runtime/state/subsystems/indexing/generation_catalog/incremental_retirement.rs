//! Publication delta candidates and a finite, fair cycle over older generations.

use std::collections::BTreeSet;
use std::ops::Bound::{Excluded, Included, Unbounded};
use std::sync::Arc;

use crate::contracts::indexes::data::definition::DerivedIndexGenerationId;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelope;
use worth_relational_branch::internal_port::indexes::data::DerivedIndexGeneration;

use super::GenerationCatalog;

impl GenerationCatalog {
    pub(in crate::internal_port::runtime::state::subsystems::indexing) fn retire_after_publication(
        &mut self,
        publication: &CanonicalCommitEnvelope,
        maximum_older_visits: usize,
        mut custody: impl FnMut(&DerivedIndexGeneration) -> (bool, bool, bool),
    ) -> Vec<Arc<DerivedIndexGeneration>> {
        let candidates = self.publication_candidates(publication.commit.commit_id);
        let end = self.retirement_end();
        let mut retired = Vec::new();
        let mut visits = 0;
        let mut consider = |id| {
            visits += 1;
            if let Some(generation) = self.retirable(id, &mut custody) {
                retired.push(Arc::clone(generation));
            }
        };

        // Stream the old range in id order, merging only the changed scopes'
        // candidates. The retained population needs no temporary inventory.
        let mut changed = candidates.into_iter().peekable();
        let mut last_older = None;
        if let Some(end) = end {
            for id in self.older_visits(end, maximum_older_visits) {
                last_older = Some(id);
                while let Some(candidate) = changed.next_if(|&candidate| candidate < id) {
                    consider(candidate);
                }
                changed.next_if_eq(&id);
                consider(id);
            }
        }
        changed.for_each(consider);
        if maximum_older_visits != 0 {
            self.finish_older_visits(end, last_older);
        }
        self.work.enumerate_inventory(visits);

        // Exact selectors and source latest choose the greatest id within
        // their matching scope. Removing a lower candidate cannot make a
        // higher candidate newly selected, so selection can borrow one cut.
        for generation in &retired {
            self.entries.remove(&generation.generation_id);
            self.remove_bindings(generation);
        }
        retired
    }

    fn publication_candidates(
        &self,
        commit: crate::contracts::history::data::coordinates::CommitId,
    ) -> BTreeSet<DerivedIndexGenerationId> {
        let mut candidates = BTreeSet::new();
        for id in self.commits.get(&commit).into_iter().flatten().copied() {
            let Some(generation) = self.entries.get(&id) else {
                continue;
            };
            candidates.insert(id);
            if let Some(previous) = self
                .scope(generation.index_id, Some(&generation.source_branch_id))
                .and_then(|scope| scope.predecessor(id))
            {
                candidates.insert(previous);
            }
        }
        candidates
    }

    fn retirable(
        &self,
        id: DerivedIndexGenerationId,
        custody: &mut impl FnMut(&DerivedIndexGeneration) -> (bool, bool, bool),
    ) -> Option<&Arc<DerivedIndexGeneration>> {
        // A performed batch still owns the promise to publish these artifacts.
        if self
            .artifact_visibility
            .get(&id)
            .is_some_and(|v| v.awaits_settlement())
        {
            return None;
        }
        let generation = self.entries.get(&id)?;
        if Arc::strong_count(generation) > 1 {
            return None;
        }
        let (global, basis_held, source_is_live) = custody(generation);
        (!self.selected_for_retention(id, generation, global, basis_held, source_is_live))
            .then_some(generation)
    }

    fn retirement_end(&self) -> Option<DerivedIndexGenerationId> {
        self.retirement_cycle_end
            .or_else(|| self.entries.last_key_value().map(|(id, _)| *id))
    }

    fn older_visits(
        &self,
        end: DerivedIndexGenerationId,
        maximum: usize,
    ) -> impl Iterator<Item = DerivedIndexGenerationId> + '_ {
        let start = self.retirement_cursor.map(Excluded).unwrap_or(Unbounded);
        self.entries
            .range((start, Included(end)))
            .take(maximum)
            .map(|(id, _)| *id)
    }

    fn finish_older_visits(
        &mut self,
        end: Option<DerivedIndexGenerationId>,
        last_visited: Option<DerivedIndexGenerationId>,
    ) {
        let Some(last) = last_visited else {
            self.retirement_cursor = None;
            self.retirement_cycle_end = None;
            return;
        };
        let end = end.expect("older range had a cycle end");
        let remains = self
            .entries
            .range((Excluded(last), Included(end)))
            .next()
            .is_some();
        self.retirement_cursor = remains.then_some(last);
        self.retirement_cycle_end = remains.then_some(end);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::contracts::identity::data::primitives::VersionId;

    fn visit_older(
        catalog: &mut GenerationCatalog,
        maximum: usize,
    ) -> Vec<DerivedIndexGenerationId> {
        let end = catalog.retirement_end().unwrap();
        let visited: Vec<_> = catalog.older_visits(end, maximum).collect();
        catalog.finish_older_visits(Some(end), visited.last().copied());
        visited
    }

    #[test]
    fn appending_generations_cannot_starve_a_previously_visited_held_prefix() {
        let mut catalog = GenerationCatalog::default();
        for id in 1..=40 {
            catalog.insert(super::super::tests::generation(id, 1, 0, id, 1, true));
        }
        assert!(visit_older(&mut catalog, 3).contains(&DerivedIndexGenerationId(1)));
        let mut revisited = false;
        for round in 0..16 {
            for offset in 1..=10 {
                let id = 40 + round * 10 + offset;
                catalog.insert(super::super::tests::generation(id, 1, 0, id, 1, true));
            }
            let visits = visit_older(&mut catalog, 3);
            assert!(
                visits.len() <= 3,
                "held entries also consume the sweep quota"
            );
            if visits.contains(&DerivedIndexGenerationId(1)) {
                revisited = true;
                break;
            }
        }
        assert!(
            revisited,
            "newer arrivals must not postpone an old hold's next eligibility check"
        );
    }
    #[test]
    fn basis_retirement_revisits_held_roots_while_new_bases_keep_arriving() {
        use super::super::super::basis_selection::BasisSelections;
        let mut bases = BasisSelections::default();
        for id in 1..=40 {
            bases.insert_generation(
                Arc::new(super::super::tests::generation(id, 1, 0, id, 1, true)),
                &im::OrdSet::new(),
            );
        }
        bases.retire(3, |_, _, _| true);
        let branch = crate::contracts::history::data::coordinates::BranchId("branch-0".into());
        let mut revisited = false;
        for round in 0..32 {
            for offset in 1..=10 {
                let id = 40 + round * 10 + offset;
                bases.insert_generation(
                    Arc::new(super::super::tests::generation(id, 1, 0, id, 1, true)),
                    &im::OrdSet::new(),
                );
            }
            bases.retire(3, |_, version, _| version != VersionId(1));
            if bases.get(Some(&branch), VersionId(1)).is_none()
                && bases.get(None, VersionId(1)).is_none()
            {
                revisited = true;
                break;
            }
        }
        assert!(
            revisited,
            "new arrivals cannot postpone an old root's next custody check"
        );
    }
}
