//! The cold build: the whole closure of an edge set, by a breadth-first walk
//! from every source, judged against the same capacity as a commit.
use super::closure::{steps, ClosureWork, Limits, ReachabilityCapacity, ReachabilityClosureStop};
use super::{ClosureKey, ReachabilityGraph};
use std::collections::{BTreeMap, VecDeque};

impl<K: ClosureKey, V: ClosureKey> ReachabilityGraph<K, V> {
    /// The closure of `edges`, built from scratch (the cold build): exact
    /// when it fits `capacity`, else over budget. Only the meter stops it.
    pub fn from_edges<E>(
        edges: super::ReachabilityEdges<K, V>,
        capacity: ReachabilityCapacity,
        meter: &mut impl FnMut(ClosureWork<V>) -> Result<(), E>,
    ) -> Result<Self, E> {
        Self::canonical(edges, capacity, meter)
    }

    /// Recompute the whole closure from the edge set by a breadth-first walk
    /// from every source, in canonical source order, stopping at the first
    /// declared limit it trips.
    pub(super) fn rederive_all<E>(
        &mut self,
        capacity: ReachabilityCapacity,
        meter: &mut impl FnMut(ClosureWork<V>) -> Result<(), E>,
    ) -> Result<(), ReachabilityClosureStop<E>> {
        self.descendants = im::OrdMap::new();
        self.ancestors = im::OrdMap::new();
        self.pairs = 0;
        let mut limits = Limits {
            capacity,
            deep: Vec::new(),
        };
        let sources: Vec<V> = self.edges.sources().collect();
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
                // Breadth-first distances are final: a deep one stops here.
                if depth > capacity.maximum_depth {
                    return Err(ReachabilityClosureStop::DepthExceeded {
                        maximum_depth: capacity.maximum_depth,
                    });
                }
                self.write_pair(source, target, depth, &mut limits, meter)?;
            }
        }
        self.settle(&limits, meter)
    }
}
