//! Ordered maps and reductions agree across policies under ceilings and cancellation.

use dst_court::{Rng, Trace};
use worth_exec::{CancellationSource, ChargedBytes, Error, ExecutionBudget, Work, WorkLedger};

use super::settle::policies;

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

fn work(
    policy: worth_exec::ExecutionRequestPolicy,
    budget: ExecutionBudget,
    source: &CancellationSource,
) -> Work {
    worth_exec::issue_root_work(policy, budget, source.token())
}

type Latch = (Result<(), Error>, Result<(), Error>, Result<(), Error>);
type Observed = (
    Result<Vec<u64>, ItemError>,
    Result<Option<u64>, ItemError>,
    WorkLedger,
    Latch,
);

pub fn step(rng: &mut Rng, step: usize, trace: &mut Trace) {
    let items: Vec<u64> = (0..rng.range(0, 24)).map(|_| rng.below(50)).collect();
    let reject = rng.chance(1, 4).then(|| rng.below(50));
    let cancel_at = rng.chance(1, 5).then(|| rng.below(50));
    let precancelled = rng.chance(1, 8);
    let budget = super::units(rng.chance(1, 2).then(|| rng.range(1, 60)));
    let nested = rng
        .chance(1, 3)
        .then(|| super::units(Some(rng.range(1, 40))));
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
        // Whether a stop was observed, then whether the next checkpoint
        // observes one, then whether it is latched from then on.
        let latch = (work.check_stop(), work.checkpoint(), work.check_stop());
        (mapped, reduced, work.ledger(), latch)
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
            (serial.3).1,
            stop,
            "the next checkpoint observes a stop exactly when one was raised"
        );
        assert_eq!((serial.3).2, stop, "an observed stop stays latched");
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
