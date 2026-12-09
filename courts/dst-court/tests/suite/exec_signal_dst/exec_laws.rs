//! `worth-exec` on its own: ordered maps, reductions and fork-joins with
//! charges, ceilings, nested scopes and in-flight cancellation must agree
//! across policies; a `ReductionTree` must equal a from-scratch build and
//! a direct fold whatever its edit order, and a refused edit must leave it
//! untouched.

use std::collections::BTreeMap;

use dst_court::{Rng, Trace};
use worth_exec::{
    CancellationSource, CanonicalBytes, ChargedBytes, Error, ExecutionBudget, Reduce,
    ReductionTree, Work, WorkLedger,
};

use super::settle::policies;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SumMax {
    sum: i64,
    max: i64,
}

impl CanonicalBytes for SumMax {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        self.sum.write_canonical(out);
        self.max.write_canonical(out);
    }
}

impl Reduce<i64> for SumMax {
    fn lift(value: &i64) -> Self {
        Self {
            sum: *value,
            max: *value,
        }
    }
    fn combine(left: &Self, right: &Self) -> Self {
        Self {
            sum: left.sum.wrapping_add(right.sum),
            max: left.max.max(right.max),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemError {
    Exec(Error),
    Rejected(u64),
}

impl From<Error> for ItemError {
    fn from(error: Error) -> Self {
        ItemError::Exec(error)
    }
}

type Tree = ReductionTree<u64, i64, SumMax>;

fn work(
    policy: worth_exec::ExecutionRequestPolicy,
    budget: ExecutionBudget,
    source: &CancellationSource,
) -> Work {
    Work::new(policy, budget, source.token())
}

pub fn step(rng: &mut Rng, step: usize, trace: &mut Trace) {
    if rng.chance(1, 2) {
        ordered_pieces(rng, step, trace);
    } else {
        reduction_tree(rng, step, trace);
    }
}

type Latch = (Result<(), Error>, Result<(), Error>, Result<(), Error>);
type Observed = (
    Result<Vec<u64>, ItemError>,
    Result<Option<u64>, ItemError>,
    Result<(u64, u64), ItemError>,
    WorkLedger,
    Latch,
);

fn ordered_pieces(rng: &mut Rng, step: usize, trace: &mut Trace) {
    let items: Vec<u64> = (0..rng.range(0, 24)).map(|_| rng.below(50)).collect();
    let reject = rng.chance(1, 4).then(|| rng.below(50));
    let cancel_at = rng.chance(1, 5).then(|| rng.below(50));
    let precancelled = rng.chance(1, 8);
    let budget = ExecutionBudget::new(rng.chance(1, 2).then(|| rng.range(0, 60)), None);
    let nested = rng
        .chance(1, 3)
        .then(|| ExecutionBudget::new(Some(rng.range(0, 40)), None));
    trace.op(step, format_args!("exec pieces items={items:?} reject={reject:?} cancel_at={cancel_at:?} precancelled={precancelled} budget={budget:?} nested={nested:?}"));
    let fired = std::sync::atomic::AtomicBool::new(false);
    let run = |policy, cancel_at: Option<u64>| -> Observed {
        let source = CancellationSource::new();
        if precancelled {
            source.cancel();
        }
        let work = work(policy, budget, &source);
        let piece = |w: &Work, item: &u64| -> Result<u64, ItemError> {
            w.charge(item % 3 + 1, ChargedBytes::new(*item))?;
            if Some(*item) == cancel_at {
                fired.store(true, std::sync::atomic::Ordering::SeqCst);
                source.cancel();
            }
            match reject {
                Some(bad) if bad == *item => Err(ItemError::Rejected(*item)),
                _ => Ok(item * 2),
            }
        };
        let mapped = match nested {
            Some(ceilings) => work.nested(ceilings, |w| w.map_ordered(&items, piece)),
            None => work.map_ordered(&items, piece),
        };
        let reduced = work.reduce(items.clone(), |w, a, b| {
            w.charge(1, ChargedBytes::ZERO)?;
            Ok::<u64, ItemError>(a.wrapping_add(*b))
        });
        let joined = work.fork_join(|w| piece(w, &7), |w| piece(w, &11));
        // Whether a stop was observed, then whether the next checkpoint
        // observes one, then whether it is latched from then on.
        let latch = (work.check_stop(), work.checkpoint(), work.check_stop());
        (mapped, reduced, joined, work.ledger(), latch)
    };
    // Pieces must be deterministic functions of their input and charge
    // answers, so a stop raised from inside a piece is compared under
    // Serial alone: there it latches, and the work answers it from then on.
    if cancel_at.is_some() {
        let serial = run(worth_exec::ExecutionRequestPolicy::Serial, cancel_at);
        let stopped = fired.load(std::sync::atomic::Ordering::SeqCst) || precancelled;
        let stop = if stopped {
            Err(Error::Cancelled)
        } else {
            Ok(())
        };
        assert_eq!(
            (serial.4).1,
            stop,
            "the next checkpoint observes a stop exactly when one was raised"
        );
        assert_eq!((serial.4).2, stop, "an observed stop stays latched");
        return;
    }
    let mut results = policies().into_iter().map(|p| (p, run(p, None)));
    let (_, serial) = results.next().expect("serial");
    for (policy, observed) in results {
        assert_eq!(
            observed, serial,
            "{policy:?}: ordered pieces diverged from Serial"
        );
    }
    if !precancelled && reject.is_none() && budget.work_units().is_none() && nested.is_none() {
        assert_eq!(
            serial.0,
            Ok(items.iter().map(|i| i * 2).collect()),
            "an unbounded map returns every item in order"
        );
    }
}

fn reduction_tree(rng: &mut Rng, step: usize, trace: &mut Trace) {
    let mut model: BTreeMap<u64, i64> = BTreeMap::new();
    let edits: Vec<(u64, Option<i64>)> = (0..rng.range(0, 40))
        .map(|_| {
            (
                rng.below(24),
                rng.chance(3, 4).then(|| rng.range(0, 200) as i64 - 100),
            )
        })
        .collect();
    trace.op(step, format_args!("reduction tree edits={edits:?}"));
    let source = CancellationSource::new();
    let unlimited = work(
        worth_exec::ExecutionRequestPolicy::Serial,
        ExecutionBudget::UNLIMITED,
        &source,
    );
    let mut tree = Tree::new();
    for (key, value) in &edits {
        let previous = model.get(key).copied();
        let rereduced = match value {
            Some(v) => {
                model.insert(*key, *v);
                tree.insert(&unlimited, *key, *v).expect("unlimited")
            }
            None => {
                model.remove(key);
                tree.remove(&unlimited, key).expect("unlimited")
            }
        };
        assert_eq!(
            rereduced.previous().copied(),
            previous,
            "edit of {key} reports the value it replaced"
        );
    }
    let fold = model
        .values()
        .map(SumMax::lift)
        .reduce(|a, b| SumMax::combine(&a, &b));
    assert_eq!(
        tree.value().copied(),
        fold,
        "incremental reduction equals a direct fold"
    );
    assert_eq!(tree.len(), model.len());
    for policy in policies() {
        let built = Tree::build(
            &work(policy, ExecutionBudget::UNLIMITED, &source),
            model.iter().map(|(k, v)| (*k, *v)).collect(),
        )
        .expect("unlimited build");
        assert_eq!(
            built.value().copied(),
            fold,
            "{policy:?}: a from-scratch build equals the incremental tree"
        );
        for key in 0..24 {
            assert_eq!(built.get(&key), tree.get(&key), "{policy:?}: lookup {key}");
        }
    }
    let tight = work(
        worth_exec::ExecutionRequestPolicy::Serial,
        ExecutionBudget::new(Some(rng.range(0, 2)), None),
        &source,
    );
    let before = (tree.value().copied(), tree.len());
    if let Err(error) = tree.insert(&tight, 1_000 + rng.below(8), 5) {
        assert!(
            matches!(error, Error::WorkCeilingReached { .. }),
            "a starved edit refuses on its ceiling: {error:?}"
        );
        assert_eq!(
            (tree.value().copied(), tree.len()),
            before,
            "a refused edit leaves the tree as it was"
        );
    }
}
