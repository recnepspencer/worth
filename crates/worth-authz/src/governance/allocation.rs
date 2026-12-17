//! Exact bipartite matching of required slots to eligible voter indices.
//! Each threshold shares one adjacency list across all its slots.

use std::collections::{BTreeMap, VecDeque};

#[derive(Default)]
pub(super) struct Allocation {
    clauses: Vec<(Vec<usize>, usize)>,
}

impl Allocation {
    pub(super) fn require(&mut self, eligible: Vec<usize>, needed: usize) {
        self.clauses.push((eligible, needed));
    }

    pub(super) fn possible(&self, voters: usize) -> bool {
        let mut owners = BTreeMap::new();
        for (eligible, needed) in &self.clauses {
            if *needed > voters - owners.len() {
                return false;
            }
            for _ in 0..*needed {
                if !augment(&mut owners, eligible) {
                    return false;
                }
            }
        }
        true
    }
}

/// Find a free voter along an alternating path, then move each displaced
/// slot to its successor. Failure means every reachable voter already owns
/// a slot whose entire candidate set is in the same saturated component.
fn augment<'a>(owners: &mut BTreeMap<usize, &'a [usize]>, slot: &'a [usize]) -> bool {
    let mut pending = VecDeque::from([(None, slot)]);
    let mut via = BTreeMap::new();
    while let Some((from, candidates)) = pending.pop_front() {
        for &voter in candidates {
            let std::collections::btree_map::Entry::Vacant(edge) = via.entry(voter) else {
                continue;
            };
            edge.insert((from, candidates));
            if let Some(&occupied) = owners.get(&voter) {
                pending.push_back((Some(voter), occupied));
                continue;
            }
            let mut next = Some(voter);
            while let Some(who) = next {
                let Some((previous, moved)) = via.remove(&who) else {
                    return false;
                };
                owners.insert(who, moved);
                next = previous;
            }
            return true;
        }
    }
    false
}
