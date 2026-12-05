//! The read-only, canonical reduction of a criss-cross's retained bases.
use std::collections::{BTreeMap, BTreeSet};

use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::{
    CompositeCommitIdentity as CommitId, CompositeRuntimeWorldCommit as Commit, RetainedMergeBases,
    RuntimeWorldBranchPort,
};

use super::WorthQueryBranchMergeDenial as Denial;

mod counter;
mod crossing;
mod record;
pub(super) use counter::CounterHistory;
pub(super) use crossing::Crossings;
pub(super) use record::VirtualRecord;

const MAX_FRONTIER: usize = 32;
const MAX_PAIR_WALKS: usize = 1024;
const MAX_STEPS: usize = 4096;

#[derive(Clone, Copy)]
struct Depth(u8);

impl Depth {
    const ROOT: Self = Self(0);

    fn descend(self) -> Result<Self, Denial> {
        const MAX_DEPTH: u8 = 32;
        if self.0 == MAX_DEPTH {
            return Err(Denial::WalkBudgetExhausted);
        }
        Ok(Self(self.0 + 1))
    }
}

/// Locates a commit while its original World retention proof lives.
#[derive(Clone, Copy)]
struct RetainedAt {
    lookup: Option<usize>,
    index: usize,
}

#[derive(Clone, Copy)]
enum Step {
    Retained(RetainedAt),
    Merge {
        left: usize,
        right: usize,
        base: usize,
    },
}

pub(super) struct RecursiveBase {
    steps: Vec<Step>,
    lookups: Vec<RetainedMergeBases>,
}

impl RecursiveBase {
    pub(super) fn plan(
        port: &RuntimeWorldBranchPort,
        execution: &ExecutionRequest<'_, '_>,
        actual: &RetainedMergeBases,
    ) -> Result<Self, Denial> {
        let mut planner = Planner {
            port,
            execution,
            actual,
            locations: BTreeMap::new(),
            pairs: BTreeMap::new(),
            reductions: BTreeMap::new(),
            steps: Vec::new(),
            lookups: Vec::new(),
        };
        if actual.commits().len() > MAX_FRONTIER {
            return Err(Denial::WalkBudgetExhausted);
        }
        planner.note(None);
        let frontier = planner.locations.keys().copied().collect::<Vec<_>>();
        planner.reduce(&frontier, Depth::ROOT)?;
        Ok(Self {
            steps: planner.steps,
            lookups: planner.lookups,
        })
    }

    pub(super) fn walked(&self) -> usize {
        self.lookups.iter().map(RetainedMergeBases::visited).sum()
    }
}

struct Planner<'a> {
    port: &'a RuntimeWorldBranchPort,
    execution: &'a ExecutionRequest<'a, 'a>,
    actual: &'a RetainedMergeBases,
    locations: BTreeMap<CommitId, RetainedAt>,
    pairs: BTreeMap<[CommitId; 2], usize>,
    reductions: BTreeMap<Vec<CommitId>, usize>,
    steps: Vec<Step>,
    lookups: Vec<RetainedMergeBases>,
}

impl Planner<'_> {
    fn reduce(&mut self, frontier: &[CommitId], depth: Depth) -> Result<usize, Denial> {
        if let Some(index) = self.reductions.get(frontier) {
            return Ok(*index);
        }
        let [first, rest @ ..] = frontier else {
            return Err(Denial::EmptyIntersection);
        };
        let mut left = self.retained(*first)?;
        for (index, next) in rest.iter().enumerate() {
            let common = self.common(&frontier[..=index], *next)?;
            let base = self.reduce(&common, depth.descend()?)?;
            let right = self.retained(*next)?;
            left = self.push(Step::Merge { left, right, base })?;
        }
        self.reductions.insert(frontier.to_vec(), left);
        Ok(left)
    }

    /// Anc(left) is the union of the ancestors of its real contributors. The
    /// maximal elements of that union intersected with Anc(right) are therefore
    /// the maximal elements of the union of the pairwise bases.
    fn common(&mut self, left: &[CommitId], right: CommitId) -> Result<Vec<CommitId>, Denial> {
        let mut candidates = BTreeSet::new();
        for member in left {
            candidates.extend(
                self.pair(*member, right)?
                    .commits()
                    .map(|base| *base.identity()),
            );
            if candidates.len() > MAX_FRONTIER {
                return Err(Denial::WalkBudgetExhausted);
            }
        }
        if left.len() == 1 {
            return Ok(candidates.into_iter().collect());
        }
        let mut maximal = Vec::new();
        for &candidate in &candidates {
            let mut dominated = false;
            let generation = self.commit(candidate).generation();
            for &later in &candidates {
                if self.commit(later).generation() <= generation {
                    continue;
                }
                let mut bases = self.pair(candidate, later)?.commits();
                if bases.len() == 1
                    && bases
                        .next()
                        .is_some_and(|base| *base.identity() == candidate)
                {
                    dominated = true;
                    break;
                }
            }
            if !dominated {
                maximal.push(candidate);
            }
        }
        Ok(maximal)
    }

    fn pair(&mut self, one: CommitId, other: CommitId) -> Result<&RetainedMergeBases, Denial> {
        let mut key = [one, other];
        key.sort_unstable();
        let index = if let Some(&index) = self.pairs.get(&key) {
            index
        } else {
            if self.pairs.len() == MAX_PAIR_WALKS {
                return Err(Denial::WalkBudgetExhausted);
            }
            let found = self.port.merge_bases_of_retained(
                self.execution,
                self.commit(key[0]),
                self.commit(key[1]),
            )?;
            if found.commits().len() > MAX_FRONTIER {
                return Err(Denial::WalkBudgetExhausted);
            }
            let index = self.lookups.len();
            self.lookups.push(found);
            self.note(Some(index));
            self.pairs.insert(key, index);
            index
        };
        Ok(&self.lookups[index])
    }

    fn commit(&self, id: CommitId) -> &Commit {
        self.locations[&id].commit(self.actual, &self.lookups)
    }

    fn note(&mut self, lookup: Option<usize>) {
        let bases = lookup.map_or(self.actual, |index| &self.lookups[index]);
        for (index, commit) in bases.commits().enumerate() {
            self.locations
                .entry(*commit.identity())
                .or_insert(RetainedAt { lookup, index });
        }
    }

    fn retained(&mut self, commit: CommitId) -> Result<usize, Denial> {
        self.push(Step::Retained(self.locations[&commit]))
    }

    fn push(&mut self, step: Step) -> Result<usize, Denial> {
        let index = self.steps.len();
        if index == MAX_STEPS {
            return Err(Denial::WalkBudgetExhausted);
        }
        self.steps.push(step);
        Ok(index)
    }
}

impl RetainedAt {
    fn commit<'a>(
        self,
        actual: &'a RetainedMergeBases,
        lookups: &'a [RetainedMergeBases],
    ) -> &'a Commit {
        self.lookup
            .map_or(actual, |index| &lookups[index])
            .commits()
            .nth(self.index)
            .expect("the plan retains its input")
    }
}

#[cfg(test)]
mod tests {
    use super::{Denial, Depth};

    #[test]
    fn recursion_refuses_at_the_depth_boundary() {
        let mut depth = Depth::ROOT;
        for _ in 0..32 {
            depth = depth.descend().expect("within the recursive walk limit");
        }
        assert!(matches!(depth.descend(), Err(Denial::WalkBudgetExhausted)));
    }
}
