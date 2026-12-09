//! `worth-exec` + `worth-signal` differential simulation: random reactive
//! DAGs with dynamic reads (pointer chases, branch switches, early
//! cutoffs, row reads and scans over a cold, fault-injecting row store),
//! memoized nodes, node removal and forks. Every settlement runs under
//! `Serial`, `Automatic(2)` and `Automatic(4)` and must agree bit-for-bit
//! (results, errors, stops, ledgers, explanations); every live node must
//! equal a cold from-scratch evaluation; a failed row load must commit
//! nothing; forks must never see each other.

mod exec_laws;
mod formula;
mod settle;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Arc;

use dst_court::{Matrix, Rng, Trace};
use worth_id::{CommitSeq, RecoveryEpoch, SchemaAspectId, Stamp};
use worth_ptree::{CountAndMaxStamp, Edit, PTree};
use worth_signal::{AspectMask, Batch, Graph, NodeId, RecipeId, RowChange, SourceId, TierTwoCache};

use super::matrix_run::run_matrix;
use formula::{eval, Cell, Env, Formula, Store, KEYS};

pub const MATRIX: Matrix = Matrix::new("exec_signal_dst", 24, 160);
const INPUTS: usize = 4;
const MAX_FORKS: usize = 3;

pub type Rows = PTree<u64, Cell, CountAndMaxStamp, Store>;
pub type SignalGraph = Graph<u64, i64, Cell, Store>;

/// A node of the model: an input's value or a derived node's formula.
#[derive(Clone, Debug)]
pub enum Spec {
    Input(i64),
    Derived(Formula, Option<RecipeId>),
}

/// One fork: the real graph beside everything needed to recompute it cold.
#[derive(Clone)]
pub struct Fork {
    pub graph: SignalGraph,
    pub rows: Rows,
    pub model_rows: BTreeMap<u64, i64>,
    /// Node index -> id and spec; `None` once removed.
    pub nodes: Vec<Option<(NodeId, Spec)>>,
    pub source: SourceId,
    pub aspect: AspectMask,
    /// Whether ids still follow declaration order (no removal yet).
    pub pristine: bool,
    /// What each node showed after this fork's last settlement.
    pub expect: BTreeMap<usize, Option<i64>>,
}

pub fn stamp(seq: u64) -> Stamp {
    Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq))
}

impl Fork {
    pub fn live(&self) -> Vec<usize> {
        (0..self.nodes.len())
            .filter(|i| self.nodes[*i].is_some())
            .collect()
    }

    pub fn next_stamp(&self) -> Stamp {
        stamp(self.graph.revision().seq().get() + 1)
    }

    pub fn ids(&self) -> Arc<Vec<NodeId>> {
        // A removed index is never read, so any id can hold its place.
        let placeholder = self.nodes[0].as_ref().expect("inputs are never removed").0;
        Arc::new(
            self.nodes
                .iter()
                .map(|n| n.as_ref().map_or(placeholder, |(id, _)| *id))
                .collect(),
        )
    }

    /// A cold, from-scratch value of every live node.
    pub fn cold(&self) -> BTreeMap<usize, i64> {
        struct Cold<'a> {
            fork: &'a Fork,
            memo: BTreeMap<usize, i64>,
        }
        impl Env for Cold<'_> {
            type Stop = std::convert::Infallible;
            fn node(&mut self, index: usize) -> Result<i64, Self::Stop> {
                if let Some(value) = self.memo.get(&index) {
                    return Ok(*value);
                }
                let value = match &self.fork.nodes[index]
                    .as_ref()
                    .expect("a live node reads only live nodes")
                    .1
                {
                    Spec::Input(value) => *value,
                    Spec::Derived(formula, _) => eval(formula, self)?,
                };
                self.memo.insert(index, value);
                Ok(value)
            }
            fn row(&mut self, key: u64) -> Result<Option<i64>, Self::Stop> {
                Ok(self.fork.model_rows.get(&key).copied())
            }
            fn scan(&mut self, low: u64, high: u64) -> Result<i64, Self::Stop> {
                Ok(self
                    .fork
                    .model_rows
                    .range(low..=high)
                    .fold(0_i64, |acc, (_, v)| acc.wrapping_add(*v)))
            }
        }
        let mut cold = Cold {
            fork: self,
            memo: BTreeMap::new(),
        };
        self.live()
            .into_iter()
            .map(|i| (i, cold.node(i).unwrap_or_else(|never| match never {})))
            .collect()
    }
}

#[test]
fn exec_signal_dst() {
    run_matrix(&MATRIX, simulate);
}

fn cold_rows(rows: &Rows) -> Rows {
    let flushed = rows.flush().expect("persist never faults here");
    match flushed.root_handle() {
        Some(root) => PTree::from_cold_root(
            rows.store().clone(),
            *root,
            flushed.len(),
            flushed.summary(),
        ),
        None => flushed,
    }
}

fn genesis(rng: &mut Rng) -> Fork {
    let store = Store::new(rng.split(), 1 + rng.index(6));
    let mut graph =
        SignalGraph::with_cache(TierTwoCache::new(NonZeroUsize::new(8).expect("non-zero")));
    let mut nodes = Vec::new();
    for _ in 0..INPUTS {
        let value = rng.range(0, 40) as i64 - 20;
        nodes.push(Some((
            graph.add_input(value).expect("input"),
            Spec::Input(value),
        )));
    }
    graph
        .commit(stamp(1), Batch::new())
        .expect("empty genesis commit");
    let aspect = graph.aspect(SchemaAspectId::new(1)).expect("aspect");
    let mut model_rows = BTreeMap::new();
    let mut edits = Vec::new();
    for key in 0..KEYS {
        if rng.chance(2, 3) {
            let value = rng.range(0, 50) as i64;
            model_rows.insert(key, value);
            edits.push(Edit::Put(
                key,
                Cell {
                    value,
                    stamp: stamp(1),
                },
            ));
        }
    }
    let rows = cold_rows(&Rows::new(store).edit_batch(edits).expect("heap edit"));
    let source = graph.add_source(rows.clone()).expect("source");
    let mut fork = Fork {
        graph,
        rows,
        model_rows,
        nodes,
        source,
        aspect,
        pristine: true,
        expect: BTreeMap::new(),
    };
    for _ in 0..rng.range(6, 12) {
        add_node(&mut fork, rng);
    }
    fork
}

pub fn add_node(fork: &mut Fork, rng: &mut Rng) -> usize {
    let formula = Formula::random(rng, &fork.live());
    let memo = rng.chance(1, 3).then(|| RecipeId::new(recipe_of(&formula)));
    let spec = formula::node(formula.clone(), fork.ids(), fork.source, fork.aspect, memo);
    let id = fork.graph.add(spec).expect("declare node");
    fork.nodes.push(Some((id, Spec::Derived(formula, memo))));
    fork.nodes.len() - 1
}

/// Equal formulas share a recipe, so their memo entries may be shared.
fn recipe_of(formula: &Formula) -> u64 {
    format!("{formula:?}")
        .bytes()
        .fold(0xCBF2_9CE4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
        })
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let mut forks = vec![genesis(&mut rng)];
    settle::unlimited(&mut forks[0], trace);
    for step in 0..steps {
        let at = rng.index(forks.len());
        match rng.weighted(&[14, 8, 5, 4, 3, 10, 4, 4, 3, 4, 3, 5]) {
            0 => set_inputs(&mut forks[at], &mut rng, step, trace),
            1 => write_rows(&mut forks[at], &mut rng, step, trace),
            2 => {
                let index = add_node(&mut forks[at], &mut rng);
                trace.op(
                    step,
                    format_args!("fork {at}: add node #{index} {:?}", forks[at].nodes[index]),
                );
            }
            3 => remove_leaf(&mut forks[at], &mut rng, step, trace),
            4 => {
                let copy = forks[at].clone();
                let target = if forks.len() < MAX_FORKS {
                    forks.push(copy);
                    forks.len() - 1
                } else {
                    let t = rng.index(MAX_FORKS);
                    forks[t] = copy;
                    t
                };
                trace.op(step, format_args!("fork {at} -> fork {target}"));
            }
            5 => {
                trace.op(step, format_args!("fork {at}: settle under every policy"));
                settle::unlimited(&mut forks[at], trace);
            }
            6 => settle::budgeted(&mut forks[at], &mut rng, step, trace),
            7 => settle::nested(&mut forks[at], &mut rng, step, trace),
            8 => settle::cancelled(&mut forks[at], step, trace),
            9 => settle::faulted(&mut forks[at], &mut rng, step, trace),
            10 => settle::hydrated(&mut forks[at], step, trace),
            _ => exec_laws::step(&mut rng, step, trace),
        }
        for (index, fork) in forks.iter().enumerate() {
            settle::check_settled_values(fork, &format!("fork {index}"));
        }
    }
}

fn set_inputs(fork: &mut Fork, rng: &mut Rng, step: usize, trace: &mut Trace) {
    let mut batch = Batch::new();
    let mut changed = Vec::new();
    for _ in 0..rng.range(1, 3) {
        let index = rng.index(INPUTS);
        let value = rng.range(0, 40) as i64 - 20;
        let (id, spec) = fork.nodes[index]
            .as_mut()
            .expect("inputs are never removed");
        batch.set(*id, value);
        *spec = Spec::Input(value);
        // An input shows its committed value at once; derived nodes wait.
        fork.expect.insert(index, Some(value));
        changed.push((index, value));
    }
    trace.op(step, format_args!("set inputs {changed:?}"));
    fork.graph
        .commit(fork.next_stamp(), batch)
        .expect("input commit");
}

fn write_rows(fork: &mut Fork, rng: &mut Rng, step: usize, trace: &mut Trace) {
    let at = fork.next_stamp();
    let mut edits = Vec::new();
    let mut changes = Vec::new();
    for _ in 0..rng.range(1, 4) {
        let key = rng.below(KEYS);
        if rng.chance(3, 4) {
            let value = rng.range(0, 50) as i64;
            fork.model_rows.insert(key, value);
            edits.push(Edit::Put(key, Cell { value, stamp: at }));
            changes.push(RowChange::Written {
                key,
                aspects: fork.aspect,
            });
        } else {
            fork.model_rows.remove(&key);
            edits.push(Edit::Remove(key));
            changes.push(RowChange::Removed { key });
        }
    }
    trace.op(step, format_args!("write rows {edits:?}"));
    fork.rows = cold_rows(
        &fork
            .rows
            .edit_batch(edits)
            .expect("no poison outside settlement"),
    );
    let mut batch = Batch::new();
    batch.rows(fork.source, fork.rows.clone(), changes);
    fork.graph.commit(at, batch).expect("row commit");
}

/// Removes a derived node no live formula can read.
fn remove_leaf(fork: &mut Fork, rng: &mut Rng, step: usize, trace: &mut Trace) {
    let read: Vec<usize> = fork
        .nodes
        .iter()
        .flatten()
        .filter_map(|(_, s)| match s {
            Spec::Derived(f, _) => Some(f.reads()),
            _ => None,
        })
        .flatten()
        .collect();
    let leaves: Vec<usize> = fork
        .live()
        .into_iter()
        .filter(|i| *i >= INPUTS && !read.contains(i))
        .collect();
    if leaves.len() < 2 {
        return;
    }
    let index = *rng.pick(&leaves).expect("a pick from a non-empty pool");
    trace.op(step, format_args!("remove leaf node #{index}"));
    let mut batch = Batch::new();
    batch.remove(fork.nodes[index].as_ref().expect("live").0);
    fork.graph
        .commit(fork.next_stamp(), batch)
        .expect("removal commit");
    fork.nodes[index] = None;
    fork.pristine = false;
}
