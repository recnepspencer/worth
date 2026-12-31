//! When children run: together when the request has workers, one after
//! another on its own thread when it has none, and once for equal questions.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;
use worth_query_host::SnapshotRead;

use worth_query_host::Confined;

use super::program::{
    apply, assembly, boarded, brought, each, f, height, report, request, rigged, summed, workers,
    Assembly, AssemblyOp, Fan, Gauge, Kind, Measure, KINDS,
};

/// Holds every arrival until `count` are present at the same time.
#[derive(Default)]
pub struct Meeting {
    present: Mutex<usize>,
    full: Condvar,
}

impl Meeting {
    pub fn join(&self, count: usize) {
        let mut present = self.present.lock().unwrap();
        *present += 1;
        self.full.notify_all();
        let (_present, late) = self
            .full
            .wait_timeout_while(present, Duration::from_secs(20), |n| *n < count)
            .unwrap();
        assert!(!late.timed_out(), "the questions never ran together");
    }
}

#[test]
fn independent_questions_run_together_on_the_requests_workers() {
    let meeting = Meeting::default();
    let measure = move |c: &Confined<'_, Assembly, Measure>, gauge: &Gauge| {
        let Gauge::Height(id) = gauge else {
            panic!("{gauge:?}")
        };
        meeting.join(4);
        Ok(height(c, *id)?)
    };
    let (_home, s) = rigged(4, measure, brought);
    let ids = apply(
        &s,
        [5, 6, 7, 8]
            .into_iter()
            .map(|height| AssemblyOp::InsertSolid {
                scope: None,
                x: f(50.),
                height,
            })
            .collect(),
    );
    let fan = Fan::batch(ids.into_iter().map(Gauge::Height));
    let answer = request(&s, |ctx| report(ctx, &fan)).unwrap();
    assert_eq!(answer, 5_06_07_08, "in asking order");
}

#[test]
fn a_serial_request_answers_a_batch_in_order_on_its_own_thread() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let ran = seen.clone();
    let measure = move |_: &Confined<'_, Assembly, Measure>, gauge: &Gauge| {
        let Gauge::Key(key) = gauge else {
            panic!("{gauge:?}")
        };
        ran.lock().unwrap().push((thread::current().id(), *key));
        Ok(u64::from(*key))
    };
    let (_home, s) = rigged(0, measure, summed);
    request(&s, |ctx| report(ctx, &Fan::keys([3, 1, 2]))).unwrap();
    let here = thread::current().id();
    assert_eq!(*seen.lock().unwrap(), [(here, 3), (here, 1), (here, 2)]);
}

#[test]
fn equal_questions_of_one_batch_share_a_single_computation() {
    for count in [0, 4] {
        let runs = Arc::new(AtomicU64::new(0));
        let ran = runs.clone();
        let measure = move |_: &Confined<'_, Assembly, Measure>, _: &Gauge| {
            ran.fetch_add(1, Ordering::SeqCst);
            // Long enough for the siblings to wait on this run.
            thread::sleep(Duration::from_millis(50));
            Ok(3)
        };
        let (_home, s) = rigged(count, measure, summed);
        let answer = request(&s, |ctx| report(ctx, &Fan::keys([1; 8]))).unwrap();
        assert_eq!(
            (answer, runs.load(Ordering::SeqCst)),
            (24, 1),
            "{count} workers"
        );
    }
}

#[test]
fn an_empty_batch_answers_nothing_and_records_nothing() {
    let measure = |_: &Confined<'_, Assembly, Measure>, gauge: &Gauge| panic!("asked {gauge:?}");
    let (home, s) = rigged(4, measure, |c, fan| {
        Ok(u64::try_from(each(c, &fan.of, true)?.len()).unwrap())
    });
    let run = || request(&s, |ctx| report(ctx, &Fan::keys([]))).unwrap();
    assert_eq!(run(), 0);
    apply(
        &s,
        vec![AssemblyOp::InsertSolid {
            scope: None,
            x: f(0.),
            height: 1,
        }],
    );
    let hits = worth_query_ops::OpsHome::new(&home)
        .memo_stats()
        .unwrap()
        .hits;
    assert_eq!(run(), 0);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .hits,
        hits + 1
    );
}

#[test]
fn a_partly_warm_batch_runs_only_what_is_missing_and_answers_in_order() {
    let (_home, s, board) = boarded(workers(4));
    let cold = request(&s, |ctx| report(ctx, &board.fan(true))).unwrap();
    let (_home, s, board) = boarded(workers(4));
    let warm = [Kind::Row, Kind::Edges, Kind::OneEdge, Kind::Query];
    let warm = Fan::batch(warm.map(|kind| board.child(kind)));
    request(&s, |ctx| report(ctx, &warm)).unwrap();
    assert_eq!(board.runs(), [1, 0, 1, 0, 1, 0, 1, 0, 0, 0]);
    assert_eq!(
        request(&s, |ctx| report(ctx, &board.fan(true))).unwrap(),
        cold
    );
    assert_eq!(board.runs(), [0, 1, 0, 1, 0, 1, 0, 1, 1, 1]);
    board.touch(&s, KINDS[0]);
    request(&s, |ctx| report(ctx, &board.fan(true))).unwrap();
    assert_eq!(board.runs(), [1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn a_batch_and_a_loop_give_the_same_answer() {
    let (_home, s) = assembly(workers(4));
    let ask = |batch| {
        let of = Fan::keys([1, 2, 3]).of;
        request(&s, |ctx| report(ctx, &Fan { of, batch })).unwrap()
    };
    assert_eq!((ask(true), ask(false)), (1_02_03, 1_02_03));
}

#[test]
fn inline_batches_use_the_full_continuation_stack() {
    use super::program::Solid;
    use crate::suite::fixture::{text, TextKey, SCOPE};
    use worth_query_decl::EntityRef;
    let threads = Arc::new(Mutex::new(Vec::new()));
    let seen = threads.clone();
    let questions: Vec<_> = (0..1000u32)
        .map(|n| {
            Gauge::Height(
                EntityRef::<Solid>::keyed(SCOPE, &TextKey(text(&format!("k{n}")))).unwrap(),
            )
        })
        .collect();
    let first = questions[0].clone();
    let (_home, s) = rigged(
        0,
        move |c, gauge| {
            let i = {
                let mut log = seen.lock().unwrap();
                log.push(thread::current().id());
                log.len()
            };
            assert_eq!(&questions[i - 1], gauge);
            match questions.get(i) {
                Some(next) => Ok(1 + each(c, &[next.clone(), next.clone()], true)?[0]),
                None => Ok(1),
            }
        },
        summed,
    );
    assert_eq!(
        request(&s, |ctx| report(ctx, &Fan::batch([first]))).unwrap(),
        1000
    );
    let mut log = threads.lock().unwrap();
    log.dedup();
    assert!(log.len() <= 23, "{} thread stacks", log.len());
}

#[test]
fn a_wide_fork_adopts_each_parent_question_once() {
    use super::program::{built, Solid};
    use crate::suite::fixture::{config, principal, text, TextKey, EDITOR, SCOPE};
    use worth_query_decl::EntityRef;
    use worth_query_open::{MemoBudget, RamDisk};
    let count: usize = 1_000;
    let expected = u64::try_from(count).unwrap();
    let budget = MemoBudget::entries((2 * count + 2).try_into().unwrap());
    let runs = Arc::new(AtomicU64::new(0));
    let ran = runs.clone();
    let home = built(
        &RamDisk::new(),
        config().workers(workers(0)).memo_budget(budget),
        move |c, gauge| {
            let Gauge::Exists(id) = gauge else {
                panic!("{gauge:?}")
            };
            assert!(!c.exists(*id)?);
            ran.fetch_add(1, Ordering::Relaxed);
            Ok(1)
        },
        move |c, _| {
            let children = Fan::batch((0..count).map(|n| {
                Gauge::Exists(
                    EntityRef::<Solid>::keyed(SCOPE, &TextKey(text(&format!("w{n}")))).unwrap(),
                )
            }));
            summed(c, &children)
        },
    );
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let fan = Fan::keys([1]);
    assert_eq!(request(&s, |ctx| report(ctx, &fan)).unwrap(), expected);
    assert_eq!(runs.load(Ordering::Relaxed), expected);
    let fork = s.branches().create("review").unwrap();
    s.branches().switch(fork).unwrap();
    // Force a new root, keeping all child questions unchanged.
    let fan = Fan::keys([2]);
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    assert_eq!(request(&s, |ctx| report(ctx, &fan)).unwrap(), expected);
    assert_eq!(runs.load(Ordering::Relaxed), expected);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .compared
            - before.compared,
        expected
    );
}
