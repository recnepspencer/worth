//! `worth-ptree` under an adversarial evictable store, checked against
//! `BTreeMap` oracles after every step: random inserts, removes, batches,
//! flushes, forks and probes, with seeded load and persist faults. A
//! refused operation must leave its input tree exactly as it was, a flush
//! must leave no resident node, and sibling forks must never see each
//! other's edits.

mod indexes;

use std::collections::BTreeMap;
use std::ops::Bound;

use super::matrix_run::run_matrix;
use dst_court::{Fault, FaultNodeStore, Matrix, Rng, Trace};
use worth_ptree::{Edit, Link, NodeBody, NodeStore, PTree, Summary};

pub const MATRIX: Matrix = Matrix::new("ptree_dst", 28, 200);
const KEYS: u64 = 400;
const MAX_FORKS: usize = 4;
const FAULT_PER_MILLE: u64 = 90;

/// Count, wrapping value sum and greatest key: a summary whose every field
/// is checkable against the oracle over any range.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    count: u64,
    sum: u64,
    max_key: Option<u16>,
}

impl Summary<u16, u64> for Tally {
    fn empty() -> Self {
        Self::default()
    }
    fn entry(key: &u16, value: &u64) -> Self {
        Self {
            count: 1,
            sum: *value,
            max_key: Some(*key),
        }
    }
    fn combine(&self, right: &Self) -> Self {
        Self {
            count: self.count + right.count,
            sum: self.sum.wrapping_add(right.sum),
            max_key: self.max_key.max(right.max_key),
        }
    }
}

type Store = FaultNodeStore<u16, u64, Tally>;
type Tree = PTree<u16, u64, Tally, Store>;
type Model = BTreeMap<u16, u64>;

fn tally<'a>(entries: impl Iterator<Item = (&'a u16, &'a u64)>) -> Tally {
    entries.fold(Tally::empty(), |acc, (k, v)| {
        acc.combine(&Tally::entry(k, v))
    })
}

struct World {
    rng: Rng,
    store: Store,
    forks: Vec<(Tree, Model)>,
    indexes: indexes::Indexes,
}

#[test]
fn ptree_dst() {
    run_matrix(&MATRIX, simulate);
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let store = Store::new(rng.split(), 1 + rng.index(8));
    let indexes = indexes::Indexes::new(&mut rng);
    let mut world = World {
        forks: vec![(Tree::new(store.clone()), Model::new())],
        rng,
        store,
        indexes,
    };
    for step in 0..steps {
        let faults = world.rng.chance(1, 2);
        world
            .store
            .set_faults(if faults { FAULT_PER_MILLE } else { 0 });
        world
            .indexes
            .set_faults(if faults { FAULT_PER_MILLE } else { 0 });
        let op = world.rng.weighted(&[22, 8, 10, 8, 5, 3, 6, 6, 4, 18]);
        let fork = world.rng.index(world.forks.len());
        match op {
            0 => insert(&mut world, fork, step, trace),
            1 => remove(&mut world, fork, step, trace),
            2 => batch(&mut world, fork, step, trace),
            3 => flush(&mut world, fork, step, trace),
            4 => branch(&mut world, fork, step, trace),
            5 => reopen(&mut world, fork, step, trace),
            6 => probe_get(&mut world, fork, step, trace),
            7 => probe_range(&mut world, fork, step, trace),
            8 => {
                trace.op(step, "evict_all");
                world.store.evict_all();
            }
            _ => world.indexes.step(&mut world.rng, step, trace),
        }
        world.store.set_faults(0);
        world.indexes.set_faults(0);
        assert_eq!(
            world.store.held_outside_cache(),
            0,
            "no tree keeps a loaded node after an operation"
        );
        for (index, (tree, model)) in world.forks.iter().enumerate() {
            check_tree(tree, model, &format!("fork {index}"));
        }
        world.indexes.check();
    }
}

fn key(rng: &mut Rng) -> u16 {
    rng.below(KEYS) as u16
}

/// Applies a refusable edit: success replaces the fork and its model; a
/// fault must leave the old tree reading exactly as the old model.
fn commit(
    world: &mut World,
    fork: usize,
    result: Result<Tree, Fault>,
    model: Model,
    trace: &mut Trace,
) {
    match result {
        Ok(tree) => world.forks[fork] = (tree, model),
        Err(Fault::Injected) => {
            trace.note("refused by an injected fault");
            let (tree, old) = &world.forks[fork];
            check_tree(tree, old, "tree after a refused edit");
        }
        Err(other) => panic!("store contract violated: {other:?}"),
    }
}

fn insert(world: &mut World, fork: usize, step: usize, trace: &mut Trace) {
    let (k, v) = (key(&mut world.rng), world.rng.next_u64());
    trace.op(step, format_args!("insert fork={fork} {k}={v}"));
    let mut model = world.forks[fork].1.clone();
    model.insert(k, v);
    let result = world.forks[fork].0.insert(k, v);
    commit(world, fork, result, model, trace);
}

fn remove(world: &mut World, fork: usize, step: usize, trace: &mut Trace) {
    let model_keys: Vec<u16> = world.forks[fork].1.keys().copied().collect();
    let k = if !model_keys.is_empty() && world.rng.chance(4, 5) {
        *world
            .rng
            .pick(&model_keys)
            .expect("a pick from a non-empty pool")
    } else {
        key(&mut world.rng)
    };
    trace.op(step, format_args!("remove fork={fork} {k}"));
    let mut model = world.forks[fork].1.clone();
    model.remove(&k);
    let result = world.forks[fork].0.remove(&k);
    commit(world, fork, result, model, trace);
}

fn batch(world: &mut World, fork: usize, step: usize, trace: &mut Trace) {
    let len = world.rng.range(0, 60) as usize;
    let mut model = world.forks[fork].1.clone();
    let mut edits = Vec::with_capacity(len);
    for _ in 0..len {
        let k = key(&mut world.rng);
        if world.rng.chance(2, 3) {
            let v = world.rng.next_u64();
            model.insert(k, v);
            edits.push(Edit::Put(k, v));
        } else {
            model.remove(&k);
            edits.push(Edit::Remove(k));
        }
    }
    trace.op(step, format_args!("edit_batch fork={fork} edits={edits:?}"));
    let result = world.forks[fork].0.edit_batch(edits);
    commit(world, fork, result, model, trace);
}

fn flush(world: &mut World, fork: usize, step: usize, trace: &mut Trace) {
    trace.op(step, format_args!("flush fork={fork}"));
    let (tree, model) = &world.forks[fork];
    let model = model.clone();
    match tree.flush() {
        Ok(flushed) => {
            assert_eq!(
                resident_nodes(&flushed, &world.store),
                0,
                "a flushed tree has no resident node"
            );
            world.store.evict_all();
            check_tree(&flushed, &model, "flushed tree after full eviction");
            world.forks[fork] = (flushed, model);
        }
        Err(Fault::Injected) => {
            trace.note("flush refused by an injected fault");
            check_tree(tree, &model, "tree after a refused flush");
        }
        Err(other) => panic!("store contract violated: {other:?}"),
    }
}

fn branch(world: &mut World, fork: usize, step: usize, trace: &mut Trace) {
    let copy = world.forks[fork].clone();
    if world.forks.len() < MAX_FORKS {
        trace.op(
            step,
            format_args!("fork {fork} -> new fork {}", world.forks.len()),
        );
        world.forks.push(copy);
    } else {
        let target = world.rng.index(MAX_FORKS);
        trace.op(step, format_args!("fork {fork} -> replace fork {target}"));
        world.forks[target] = copy;
    }
}

/// A flushed tree reopened from its root handle alone reads identically.
fn reopen(world: &mut World, fork: usize, step: usize, trace: &mut Trace) {
    trace.op(step, format_args!("reopen fork={fork} from its cold root"));
    let (tree, model) = &world.forks[fork];
    let Some(root) = tree.root_handle() else {
        trace.note("root is resident or empty; nothing to reopen");
        return;
    };
    let reopened = Tree::from_cold_root(world.store.clone(), *root, tree.len(), tree.summary());
    world.store.evict_all();
    check_tree(&reopened, model, "tree reopened from its cold root");
}

fn probe_get(world: &mut World, fork: usize, step: usize, trace: &mut Trace) {
    let k = key(&mut world.rng);
    trace.op(step, format_args!("get fork={fork} {k}"));
    let (tree, model) = &world.forks[fork];
    match tree.get(&k) {
        Ok(found) => assert_eq!(found.map(|v| *v), model.get(&k).copied(), "get {k}"),
        Err(fault) => assert_eq!(fault, Fault::Injected, "only injected faults refuse reads"),
    }
}

fn probe_range(world: &mut World, fork: usize, step: usize, trace: &mut Trace) {
    let (a, b) = (key(&mut world.rng), key(&mut world.rng));
    trace.op(step, format_args!("range_summary fork={fork} {a}..={b}"));
    let (tree, model) = &world.forks[fork];
    let expected = if a <= b {
        tally(model.range(a..=b))
    } else {
        Tally::empty()
    };
    match tree.range_summary(&a..=&b) {
        Ok(found) => assert_eq!(found, expected, "range_summary {a}..={b}"),
        Err(fault) => assert_eq!(fault, Fault::Injected, "only injected faults refuse reads"),
    }
}

/// Resident links reachable from the root, walking cold pages with faults off.
fn resident_nodes(tree: &Tree, store: &Store) -> usize {
    let Some(root) = tree.root_handle() else {
        return usize::from(!tree.is_empty());
    };
    store.quiet(|| {
        let mut pending = vec![*root];
        let mut resident = 0;
        while let Some(handle) = pending.pop() {
            let node = store.load(&handle).expect("a persisted page loads");
            if let NodeBody::Branch(children) = node.body() {
                for child in children {
                    match child.link() {
                        Link::Cold(handle) => pending.push(*handle),
                        Link::Resident(_) => resident += 1,
                    }
                }
            }
        }
        resident
    })
}

/// Full equality with the oracle through every read path, faults off.
fn check_tree(tree: &Tree, model: &Model, what: &str) {
    tree.store().quiet(|| {
        assert_eq!(tree.len(), model.len(), "{what}: len");
        assert_eq!(tree.summary(), tally(model.iter()), "{what}: root summary");
        let entries: Vec<(u16, u64)> = tree.iter().map(|e| e.expect("quiet iteration")).collect();
        let expected: Vec<(u16, u64)> = model.iter().map(|(k, v)| (*k, *v)).collect();
        assert_eq!(entries, expected, "{what}: iter");
        let (lo, hi) = (KEYS as u16 / 4, KEYS as u16 * 3 / 4);
        let mut visited = Vec::new();
        tree.visit(
            (Bound::Included(lo), Bound::Excluded(hi)),
            |_| true,
            |k, v| visited.push((*k, *v)),
        )
        .expect("quiet visit");
        let window: Vec<(u16, u64)> = model.range(lo..hi).map(|(k, v)| (*k, *v)).collect();
        assert_eq!(visited, window, "{what}: visit {lo}..{hi}");
        for k in [0, lo, hi, KEYS as u16 - 1] {
            let found = tree.get(&k).expect("quiet get").map(|v| *v);
            assert_eq!(found, model.get(&k).copied(), "{what}: get {k}");
        }
    });
}
