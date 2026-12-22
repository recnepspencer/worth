//! When children run: together when the request has workers, one after
//! another on its own thread when it has none, and once for equal demands.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::Duration;

use worth_query_host::Reading;

use super::program::{assembly, edit, height, report, request, solid, workers, Measure, Report};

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
        assert!(!late.timed_out(), "the demands never ran together");
    }
}

#[test]
fn independent_demands_run_together_on_the_requests_workers() {
    let (_home, s) = assembly(workers(4));
    let ids = edit(&s, |d| {
        [5, 6, 7, 8]
            .into_iter()
            .map(|h| d.insert(solid(50., h)))
            .collect::<Result<Vec<_>, _>>()
    });
    let rows: Vec<_> = ids.iter().map(|id| (*id, [id.id()])).collect();
    let meeting = Meeting::default();
    let heights = Mutex::new(Vec::new());
    request(&s, |ctx| {
        ctx.snapshot().produce::<Report>(report(), |c| {
            let answers = c.produce_ordered::<Measure, _>(
                ctx.work(),
                &rows,
                |(_, rows)| Reading::for_rows(b"solid", rows),
                |c, _, (id, _)| {
                    meeting.join(rows.len());
                    height(c, *id)
                },
            )?;
            *heights.lock().unwrap() = answers;
            Ok(0)
        })
    })
    .unwrap();
    assert_eq!(*heights.lock().unwrap(), [5, 6, 7, 8], "in demand order");
}

#[test]
fn a_serial_request_runs_its_demands_in_order_on_its_own_thread() {
    let (_home, s) = assembly(workers(0));
    let seen = Mutex::new(Vec::new());
    let keys = [[3u8], [1], [2]];
    request(&s, |ctx| {
        ctx.snapshot().produce::<Report>(report(), |c| {
            let answers = c.produce_ordered::<Measure, _>(
                ctx.work(),
                &keys,
                |key| Reading::for_rows(key, &[]),
                |_, _, key| {
                    seen.lock().unwrap().push((thread::current().id(), key[0]));
                    Ok(u64::from(key[0]))
                },
            )?;
            Ok(answers.iter().sum())
        })
    })
    .unwrap();
    let here = thread::current().id();
    assert_eq!(*seen.lock().unwrap(), [(here, 3), (here, 1), (here, 2)]);
}

#[test]
fn equal_demands_of_one_batch_share_a_single_computation() {
    for count in [0, 4] {
        let (_home, s) = assembly(workers(count));
        let runs = AtomicU64::new(0);
        let answer = request(&s, |ctx| {
            ctx.snapshot().produce::<Report>(report(), |c| {
                let answers = c.produce_ordered::<Measure, _>(
                    ctx.work(),
                    &[(); 8],
                    |()| Reading::for_rows(b"same", &[]),
                    |_, _, ()| {
                        runs.fetch_add(1, Ordering::SeqCst);
                        // Long enough for the siblings to wait on this run.
                        thread::sleep(Duration::from_millis(50));
                        Ok(3)
                    },
                )?;
                Ok(answers.iter().sum())
            })
        })
        .unwrap();
        assert_eq!((answer, runs.into_inner()), (24, 1), "{count} workers");
    }
}

#[test]
fn an_empty_batch_answers_nothing_and_records_nothing() {
    let (home, s) = assembly(workers(4));
    let run = || {
        request(&s, |ctx| {
            ctx.snapshot().produce::<Report>(report(), |c| {
                let none: &[[u8; 1]] = &[];
                let answers = c.produce_ordered::<Measure, _>(
                    ctx.work(),
                    none,
                    |key| Reading::for_rows(key, &[]),
                    |_, _, _| Ok(1),
                )?;
                Ok(u64::try_from(answers.len()).unwrap())
            })
        })
        .unwrap()
    };
    assert_eq!(run(), 0);
    edit(&s, |d| d.insert(solid(0., 1)));
    let hits = home.memo_stats().unwrap().hits;
    assert_eq!(run(), 0);
    assert_eq!(home.memo_stats().unwrap().hits, hits + 1);
}
