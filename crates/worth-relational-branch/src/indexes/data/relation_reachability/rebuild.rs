//! The cold build: the whole closure of an edge set, by a breadth-first walk
//! from every source, judged against the same capacity as a commit.
use super::closure::{steps, ClosureWork, Limits, ReachabilityCapacity, ReachabilityClosureStop};
use super::RelationReachabilityIndex;
use crate::identity::data::EntityId;
use std::collections::{BTreeMap, VecDeque};

impl RelationReachabilityIndex {
    /// The closure of `edges`, built from scratch (the cold build).
    pub fn from_edges<E>(
        edges: super::ReachabilityEdges,
        capacity: ReachabilityCapacity,
        meter: &mut impl FnMut(ClosureWork) -> Result<(), E>,
    ) -> Result<Self, ReachabilityClosureStop<E>> {
        let mut index = Self {
            edges,
            ..Self::default()
        };
        index.rederive_all(capacity, meter)?;
        Ok(index)
    }

    /// Recompute the whole closure from the edge set by a breadth-first walk
    /// from every source. The cold build and reconstruction audits use it.
    pub fn rederive_all<E>(
        &mut self,
        capacity: ReachabilityCapacity,
        meter: &mut impl FnMut(ClosureWork) -> Result<(), E>,
    ) -> Result<(), ReachabilityClosureStop<E>> {
        self.descendants = im::OrdMap::new();
        self.ancestors = im::OrdMap::new();
        self.pairs = 0;
        let mut limits = Limits {
            capacity,
            deep: Vec::new(),
        };
        let sources: Vec<EntityId> = self.edges.sources().collect();
        for source in sources {
            let mut distance = BTreeMap::new();
            let mut queue = VecDeque::from([(source, 0_u32)]);
            while let Some((current, depth)) = queue.pop_front() {
                let next = depth.saturating_add(1);
                for successor in self.edges.successors(current) {
                    steps(meter, 1)?;
                    if distance.contains_key(&successor) {
                        continue;
                    }
                    distance.insert(successor, next);
                    queue.push_back((successor, next));
                }
            }
            for (target, depth) in distance {
                self.write_pair(source, target, depth, &mut limits, meter)?;
            }
        }
        self.settle(&limits, meter)
    }
}
