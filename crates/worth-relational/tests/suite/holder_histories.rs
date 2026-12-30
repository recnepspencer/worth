//! Small synthetic commit graphs drive the production holder walks. The
//! oracle labels births on opposite sides of withdrawal, independent of
//! merge bases and of the paths the importer decides to traverse.
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{CommitId, EntityId, TableId};

#[path = "../../src/kernel/mod.rs"]
#[expect(
    dead_code,
    unused_imports,
    reason = "the tests use only the correspondence and component decisions of this kernel"
)]
pub(super) mod kernel;
use kernel::{
    accepted_correspondence, classify_import, correspondence_step, fresh_correspondence,
    import_source, transport, Bridge, Correspondence, TransportDecision,
};

#[path = "../../src/commit/emissions/import/search.rs"]
mod search;
use search::{Pair, Point, Search};

#[derive(Clone, Copy, Debug)]
enum Route {
    Merge,
    Pick,
    Adopt,
}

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
            (self.point(a).unwrap(), self.point(b).unwrap()),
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

    fn import(&mut self, a: usize, b: usize, route: Route) -> Option<usize> {
        let source = import_source(
            matches!(route, Route::Merge).then_some(b),
            matches!(route, Route::Pick).then_some(b),
            matches!(route, Route::Adopt).then_some(b),
        );
        let evidence = source.map(|head| self.compare(a, head));
        let life = classify_import(true, evidence.map(|(decision, _)| decision));
        let births = self.nodes[a].births | self.nodes[b].births;
        let separated = births == (OLD | NEW);
        if transport(life, true) == TransportDecision::Refuse {
            let (_, withdrawn) = evidence.unwrap();
            if self.nodes[a].births == OLD && separated {
                assert!(withdrawn, "existing target posting escaped withdrawal");
            }
            return None;
        }
        assert!(
            !separated,
            "{route:?} connected the old and replacement births at {a}, {b}"
        );
        let holder = self.nodes[a].holder;
        match route {
            Route::Merge => {
                self.bridges.insert(
                    (self.point(a).unwrap(), self.point(b).unwrap()),
                    evidence.unwrap().0,
                );
                Some(self.push([Some(a), Some(b)], holder, births))
            }
            // Single-parent publication preserves the receiving lot's history.
            Route::Pick | Route::Adopt => {
                Some(self.push([Some(a), None], holder, self.nodes[a].births))
            }
        }
    }

    fn post(&mut self, source: usize) -> usize {
        let node = &self.nodes[source];
        self.push([Some(source), None], node.holder, node.births)
    }
}

#[test]
fn missing_evidence_never_certifies_a_binding() {
    let source = import_source::<usize>(None, None, None);
    assert_eq!(source, None);
    let life = classify_import(true, None);
    assert_eq!(transport(life, true), TransportDecision::Refuse);
}

#[test]
fn randomized_merges_preserve_clean_histories_and_separate_withdrawn_births() {
    histories(false);
}

#[test]
fn randomized_picks_and_gestures_obey_the_same_history_as_merges() {
    histories(true);
}

fn histories(mixed: bool) {
    let mut seed = 0x13d1_59ef_u32;
    let mut draw = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize
    };
    let mut clean = 0;
    let mut separated = 0;
    let mut refused_adoptions = 0;
    let mut refused_picks = 0;
    for trial in 0..2048 {
        let mut dag = History::default();
        let root = dag.push([None, None], None, 0);
        let dev = dag.birth(root, 0);
        let aux = dag.birth(root, 0);
        let mut withdrawal = None;
        let mut heads = if trial % 2 == 0 {
            [dag.birth(root, 0), dag.birth(root, 0), dev, aux]
        } else {
            let old = dag.birth(root, OLD);
            let empty = dag.push([Some(old), None], None, 0);
            withdrawal = Some((empty, dag.nodes[old].holder));
            let edit = dag.push([Some(old), None], dag.nodes[old].holder, OLD);
            let kept = dag.push([Some(edit), Some(empty)], dag.nodes[old].holder, OLD);
            [dag.birth(empty, NEW), kept, dev, aux]
        };
        for step in 0..12 {
            let into = draw() % 4;
            let from = (into + 1 + draw() % 3) % 4;
            let a = heads[into];
            let route = if !mixed {
                Route::Merge
            } else if step == 0 {
                Route::Pick
            } else {
                match draw() % 3 {
                    0 => Route::Merge,
                    1 => Route::Pick,
                    _ => Route::Adopt,
                }
            };
            let b = if matches!(route, Route::Adopt) {
                // Fork at an ancestor of the parent. An empty withdrawal
                // permits a revert in the gesture but cannot erase the past.
                let gesture = match withdrawal {
                    Some((empty, old))
                        if dag.nodes[a].past & (1 << empty) != 0 && dag.nodes[a].births == NEW =>
                    {
                        dag.push([Some(empty), None], old, OLD)
                    }
                    _ => dag.birth(root, 0),
                };
                dag.post(gesture)
            } else {
                heads[from] = dag.post(heads[from]);
                heads[from]
            };
            let labels = dag.nodes[a].births | dag.nodes[b].births;
            let result = dag.import(a, b, route);
            if let Some(next) = result {
                heads[into] = next;
            }
            if trial % 2 == 0 {
                assert!(result.is_some(), "false refusal in clean history {trial}");
                clean += 1;
            } else if labels == (OLD | NEW) {
                assert!(result.is_none(), "bad rebind in history {trial}");
                separated += 1;
                refused_adoptions += usize::from(matches!(route, Route::Adopt));
                refused_picks += usize::from(matches!(route, Route::Pick));
            }
        }
    }
    if mixed {
        assert!(refused_adoptions > 100);
        assert!(refused_picks > 100);
    }
    assert!(separated > 1000);
    assert_eq!(clean, 1024 * 12);
}
