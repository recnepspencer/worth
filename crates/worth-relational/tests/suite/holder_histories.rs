//! Small synthetic commit graphs drive the production holder walks. The
//! oracle labels births on opposite sides of withdrawal, independent of
//! merge bases and of the paths the importer decides to traverse.
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{CommitId, EntityId, TableId};

#[path = "../../src/kernel/mod.rs"]
#[expect(
    dead_code,
    unused_imports,
    reason = "the walk uses only the correspondence decisions of this kernel"
)]
mod kernel;
use kernel::{accepted_correspondence, correspondence_step, Correspondence};

#[path = "../../src/commit/emissions/import/search.rs"]
mod search;
use search::{Bridge, Pair, Point, Search};

const OLD: u8 = 1;
const NEW: u8 = 2;

#[derive(Default)]
struct Node {
    parents: [Option<usize>; 2],
    holder: Option<EntityId>,
    past: u64,
    births: u8,
}

#[derive(Default)]
struct History {
    nodes: Vec<Node>,
    // Earlier merge decisions are available in topological order.
    bridges: BTreeMap<Pair, Bridge>,
}

fn commit(i: usize) -> CommitId {
    CommitId::from_bytes([i as u8; 32])
}

impl History {
    fn push(&mut self, parents: [Option<usize>; 2], holder: Option<EntityId>, births: u8) -> usize {
        let id = self.nodes.len();
        let past = parents
            .iter()
            .flatten()
            .fold(1u64 << id, |p, &i| p | self.nodes[i].past);
        self.nodes.push(Node {
            parents,
            holder,
            past,
            births,
        });
        id
    }

    fn birth(&mut self, parent: usize, label: u8) -> usize {
        let holder = EntityId::new(TableId::new(1), self.nodes.len() as u64, 0);
        self.push([Some(parent), None], Some(holder), label)
    }

    fn point(&self, i: usize) -> Option<Point> {
        self.nodes[i].holder.map(|id| (commit(i), id))
    }

    fn compare(&self, a: usize, b: usize) -> (Bridge, bool) {
        let shared = self.nodes[a].past & self.nodes[b].past;
        let mut bases = shared;
        for (i, node) in self.nodes.iter().enumerate() {
            if shared & (1 << i) != 0 {
                bases &= !(node.past ^ (1 << i));
            }
        }
        let mut required = BTreeSet::new();
        let mut prior = BTreeSet::new();
        for (i, node) in self.nodes.iter().enumerate() {
            if bases & (1 << i) == 0 {
                continue;
            }
            if let Some(at) = self.point(i) {
                required.insert(at);
            } else {
                prior.extend(
                    self.nodes
                        .iter()
                        .enumerate()
                        .filter_map(|(j, n)| n.holder.filter(|_| node.past & (1 << j) != 0)),
                );
            }
        }
        let mut search = Search::new(
            (Some(commit(a)), Some(commit(b))),
            (self.nodes[a].holder.unwrap(), self.nodes[b].holder.unwrap()),
            required,
            prior.into(),
            true,
        );
        loop {
            if let Some(decision) = search.decision() {
                return (decision, search.withdrawn_on_source());
            }
            let missing = search
                .visit(&self.bridges, |id| {
                    let [first, second] = self.nodes[usize::from(id.to_bytes()[0])].parents;
                    Ok::<_, ()>((
                        first.and_then(|i| self.point(i)),
                        second.and_then(|i| self.point(i)),
                    ))
                })
                .unwrap();
            assert!(missing.is_none());
        }
    }

    fn sync(&mut self, heads: &mut [usize; 4], into: usize, from: usize) -> bool {
        let a = heads[into];
        let source = heads[from];
        let node = &self.nodes[source];
        let b = self.push([Some(source), None], node.holder, node.births);
        heads[from] = b;
        let (decision, withdrawn) = self.compare(a, b);
        let births = self.nodes[a].births | self.nodes[b].births;
        let separated = births == (OLD | NEW);
        if matches!(decision, Bridge::Unrelated) {
            if self.nodes[a].births == OLD && separated {
                assert!(withdrawn, "existing target posting escaped withdrawal");
            }
            return false;
        }
        assert!(
            !separated,
            "a merge connected the old and replacement births at {a}, {b}"
        );
        self.bridges
            .insert((self.point(a).unwrap(), self.point(b).unwrap()), decision);
        heads[into] = self.push([Some(a), Some(b)], self.nodes[a].holder, births);
        true
    }
}

#[test]
fn randomized_merges_preserve_clean_histories_and_separate_withdrawn_births() {
    let mut seed = 0x13d1_59ef_u32;
    let mut draw = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize
    };
    let mut clean = 0;
    let mut separated = 0;
    for trial in 0..2048 {
        let mut dag = History::default();
        let root = dag.push([None, None], None, 0);
        let dev = dag.birth(root, 0);
        let aux = dag.birth(root, 0);
        let mut heads = if trial % 2 == 0 {
            [dag.birth(root, 0), dag.birth(root, 0), dev, aux]
        } else {
            let old = dag.birth(root, OLD);
            let empty = dag.push([Some(old), None], None, 0);
            let edit = dag.push([Some(old), None], dag.nodes[old].holder, OLD);
            let kept = dag.push([Some(edit), Some(empty)], dag.nodes[old].holder, OLD);
            [dag.birth(empty, NEW), kept, dev, aux]
        };
        for _ in 0..12 {
            let into = draw() % 4;
            let from = (into + 1 + draw() % 3) % 4;
            let labels = dag.nodes[heads[into]].births | dag.nodes[heads[from]].births;
            let landed = dag.sync(&mut heads, into, from);
            if trial % 2 == 0 {
                assert!(landed, "false refusal in clean history {trial}");
                clean += 1;
            } else if labels == (OLD | NEW) {
                assert!(!landed, "bad rebind in history {trial}");
                separated += 1;
            }
        }
    }
    assert!(separated > 1000);
    assert_eq!(clean, 1024 * 12);
}
