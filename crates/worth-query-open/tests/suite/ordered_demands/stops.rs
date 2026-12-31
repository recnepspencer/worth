//! A stopped batch refuses with its stop, and nothing it interrupted is
//! kept or served as an answer: not a child that carried on, not a parent
//! that handled the refusal.
use std::sync::{Arc, Mutex};
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_host::{ChargedBytes, Confined, Error, Home, Session, Work};

use super::program::{each, job, report, request, rigged, Assembly, Fan, Gauge};
use crate::suite::fixture::budget;

/// What a child does before it answers its key.
type Doing = dyn Fn(&Work, u64) -> Result<(), Error> + Send + Sync;

/// A parent that answers 0 however its batch refused, over the children 1 to
/// 4.
struct Tolerant {
    home: Home<Assembly>,
    s: Session<Assembly>,
    doing: Arc<Mutex<Arc<Doing>>>,
    ran: Arc<Mutex<Vec<u64>>>,
    seen: Arc<Mutex<Option<Error>>>,
}

impl Tolerant {
    fn new(count: usize) -> Self {
        let calm: Arc<Doing> = Arc::new(|_, _| Ok(()));
        let doing = Arc::new(Mutex::new(calm));
        let (ran, seen) = <(Arc<Mutex<Vec<u64>>>, Arc<Mutex<Option<Error>>>)>::default();
        let (child, runs, saw) = (doing.clone(), ran.clone(), seen.clone());
        let (home, s) = rigged(
            count,
            move |c: &Confined<'_, Assembly, _>, gauge| {
                let Gauge::Key(key) = gauge else {
                    panic!("{gauge:?}")
                };
                let key = u64::from(*key);
                runs.lock().unwrap().push(key);
                let act = child.lock().unwrap().clone();
                c.with_work(|_, work| Ok(act(work, key)?))?;
                Ok(key)
            },
            move |c, fan| match each(c, &fan.of, true) {
                Ok(answers) => Ok(answers.iter().sum()),
                Err(error) => {
                    *saw.lock().unwrap() = Some(error.into());
                    Ok(0)
                }
            },
        );
        Self {
            home,
            s,
            doing,
            ran,
            seen,
        }
    }

    fn with(self, act: impl Fn(&Work, u64) -> Result<(), Error> + Send + Sync + 'static) -> Self {
        *self.doing.lock().unwrap() = Arc::new(act);
        self
    }

    fn fan() -> Fan {
        Fan::keys(1..=4)
    }

    /// How the batch refused its parent.
    fn seen(&self) -> Error {
        self.seen.lock().unwrap().take().unwrap()
    }

    /// The answer to an unhurried request, with the children it ran.
    fn afterwards(&self) -> (u64, Vec<u64>) {
        *self.doing.lock().unwrap() = Arc::new(|_, _| Ok(()));
        self.ran.lock().unwrap().clear();
        let answer = request(&self.s, |ctx| report(ctx, &Self::fan())).unwrap();
        let mut ran = std::mem::take(&mut *self.ran.lock().unwrap());
        ran.sort_unstable();
        (answer, ran)
    }
}

#[test]
fn a_cancelled_batch_refuses_and_leaves_no_answer_that_carried_on() {
    for count in [0, 4] {
        let cancel = worth_query_ops::CancellationSource::new();
        let stop = cancel.token();
        // Every child is interrupted, and none of them looks.
        let t = Tolerant::new(count).with(move |_, _| {
            cancel.cancel();
            Ok(())
        });
        let job =
            t.s.pin()
                .unwrap()
                .compute_job(budget(1_000, 1 << 20), stop)
                .unwrap();
        let stopped = job.run(|ctx| {
            let answer = report(ctx, &Tolerant::fan());
            // The parent answered 0, which the stop overrides.
            assert_eq!(
                answer.unwrap_err().interruption(),
                Some(worth_query_host::Interruption::Cancelled)
            );
            Ok(())
        });
        assert_eq!(
            stopped.unwrap_err().interruption(),
            Some(worth_query_host::Interruption::Cancelled)
        );
        assert_eq!(
            t.seen().interruption(),
            Some(worth_query_host::Interruption::Cancelled)
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(&t.home)
                .memo_stats()
                .unwrap()
                .resident,
            0
        );
        assert_eq!(t.afterwards(), (10, vec![1, 2, 3, 4]), "{count} workers");
    }
}

#[test]
fn a_batch_past_its_budget_stops_where_a_serial_one_does() {
    let observe = |count| {
        let t = Tolerant::new(count).with(|work, _| {
            let _ignored = work.charge(2, ChargedBytes::ZERO);
            Ok(())
        });
        // The parent and the first two children fit, the third passes the
        // ceiling. It is ample for each child alone, so a worker may finish
        // the third one early. It still counts in asking order.
        let stop = Some(worth_query_host::Interruption::BudgetExceeded);
        let stopped = job(&t.s, 9).run(|ctx| {
            let answer = report(ctx, &Tolerant::fan());
            assert_eq!(answer.unwrap_err().interruption(), stop);
            Ok(())
        });
        assert_eq!(stopped.unwrap_err().interruption(), stop);
        assert_eq!(t.seen().interruption(), stop);
        assert_eq!(t.afterwards().0, 10, "the handled refusal was not kept");
        let spent = job(&t.s, 5).run(|ctx| report(ctx, &Tolerant::fan()));
        let (answer, ledger) = spent.unwrap();
        assert_eq!(
            (answer, ledger.work_units()),
            (10, 0),
            "warm answers are free"
        );
    };
    for count in [0, 1, 4] {
        observe(count);
    }
}

#[test]
fn a_batch_charges_the_request_the_same_on_any_number_of_workers() {
    let spent = |count| {
        let t =
            Tolerant::new(count).with(|work, key| Ok(work.charge(key, ChargedBytes::new(key))?));
        let ran = job(&t.s, 1_000).run(|ctx| report(ctx, &Tolerant::fan()));
        let (sum, ledger) = ran.unwrap();
        (sum, ledger.work_units(), ledger.charged_bytes().get())
    };
    // Five recipes ran, and charged ten units more.
    assert_eq!(spent(0), (10, 15, 10));
    assert_eq!(spent(4), spent(0));
}

#[test]
fn a_panicking_child_refuses_the_batch_and_releases_everyone_waiting_on_it() {
    for count in [0, 4] {
        let t = Tolerant::new(count).with(|_, key| {
            assert!(key != 2, "the second child gives up");
            Ok(())
        });
        let handled = request(&t.s, |ctx| report(ctx, &Tolerant::fan()));
        assert_eq!(handled.unwrap(), 0);
        let stats = worth_query_ops::OpsHome::new(&t.home)
            .diagnostics()
            .reading_stats();
        assert_eq!((stats.staged, stats.read_units), (0, 0));
        let seen = t.seen();
        assert!(
            matches!(seen, ref __e if __e.interruption() == Some(worth_query_host::Interruption::WorkerPanicked)),
            "{seen:?}"
        );
        let (answer, ran) = t.afterwards();
        assert_eq!(answer, 10, "the fallback was not kept");
        assert!(ran.contains(&2), "the panicked child runs again");
    }
}
