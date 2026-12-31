//! What a parent records and what invalidates it do not depend on how many
//! workers ran its children, nor on the order they finished in.
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use worth_query_decl::EntityRef;
use worth_query_host::Demanded;
use worth_query_open::RamDisk;

use super::program::{
    apply, audited, boarded, brought, built, each, f, height, measured, observe, report, request,
    rigged, workers, AssemblyOp, Audit, Board, Fan, Gauge, Kind, Report, Runs, KINDS,
};
use crate::suite::fixture::{config, principal, EDITOR};
use crate::suite::one_job::{runs, SaveOnce};

const WAL: &str = "wal/0000000000000001.wal";

/// Releases positions in reverse, so the last question finishes first.
#[derive(Default)]
struct Backwards {
    done: Mutex<usize>,
    moved: Condvar,
}

impl Backwards {
    fn wait_for_later(&self, at: usize, count: usize) {
        let (done, late) = self
            .moved
            .wait_timeout_while(self.done.lock().unwrap(), Duration::from_secs(20), |done| {
                *done < count - 1 - at
            })
            .unwrap();
        assert!(
            !late.timed_out(),
            "question {at} ran without the later ones"
        );
        drop(done);
    }

    fn finish(&self) {
        *self.done.lock().unwrap() += 1;
        self.moved.notify_all();
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Order {
    Loop,
    Batch,
    /// As a batch whose children finish last to first.
    Reversed,
    /// As a loop that supplies its last child's answer without asking.
    Short,
}

/// Every byte the home logged after one parent and its children were saved.
fn logged(count: usize, order: Order) -> Vec<u8> {
    let disk = RamDisk::new();
    let runs = Runs::default();
    let (counted, backwards) = (runs.clone(), Arc::new(Backwards::default()));
    let home = audited(
        &disk,
        config().workers(workers(count)),
        move |c, gauge| {
            let at = match gauge {
                Gauge::Child(kind, _) => KINDS.iter().position(|k| k == kind),
                Gauge::Grandchild(..)
                | Gauge::Height(_)
                | Gauge::Exists(_)
                | Gauge::Touching(_)
                | Gauge::Key(_) => None,
            };
            let at = at.filter(|_| order == Order::Reversed);
            if let Some(at) = at {
                backwards.wait_for_later(at, KINDS.len());
            }
            let answer = measured(c, gauge, &counted);
            if at.is_some() {
                backwards.finish();
            }
            answer
        },
        brought,
        // The same question and the same answer, so only what the parent
        // rests on can differ.
        move |c, fan| {
            let batch = matches!(order, Order::Batch | Order::Reversed);
            let mut of = fan.of.clone();
            if order == Order::Short {
                of.pop();
                return Ok(brought(c, &Fan { of, batch })? * 100 + 67);
            }
            brought(c, &Fan { of, batch })
        },
    );
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let board = Board::new(&s, runs);
    let before = disk.contents(WAL).unwrap();
    let pin = s.pin().unwrap();
    let last = board.fan(true).of.pop().unwrap();
    home.persist::<Audit>(&pin, &board.fan(true)).unwrap();
    // Either way every child is saved by now.
    home.persist::<super::program::Measure>(&pin, &last)
        .unwrap();
    let after = disk.contents(WAL).unwrap();
    assert!(after.len() > before.len(), "the evidence was saved");
    after
}

#[test]
fn the_recorded_footprint_is_byte_identical_to_a_serial_loop_on_any_schedule() {
    let serial = logged(0, Order::Loop);
    assert!(
        logged(0, Order::Loop) == serial,
        "two serial homes log the same bytes"
    );
    assert!(
        logged(0, Order::Short) != serial,
        "a dropped child would show"
    );
    for count in [0, 1, 2, 8] {
        assert!(logged(count, Order::Batch) == serial, "{count} workers");
    }
    assert!(logged(8, Order::Reversed) == serial, "finished backwards");
}

/// What each edit reran and answered: the parent, its children, the value.
fn transcript(count: usize, batch: bool) -> Vec<(u64, [u64; 10], u64)> {
    let (home, s, board) = boarded(workers(count));
    let observe = || observe(&home, &s, &board, batch);
    let mut seen = vec![observe(), observe()];
    apply(
        &s,
        vec![
            AssemblyOp::RelateContact {
                from: board.ids[10],
                to: board.ids[11],
            },
            AssemblyOp::InsertSolid {
                scope: None,
                x: f(50.),
                height: 9,
            },
        ],
    );
    seen.push(observe());
    for kind in KINDS {
        board.touch(&s, kind);
        seen.push(observe());
        seen.push(observe());
    }
    seen
}

#[test]
fn an_edit_reruns_exactly_the_children_it_reaches_and_their_parent() {
    let serial = transcript(0, false);
    let idle = [0; 10];
    assert_eq!((serial[0].0, serial[0].1), (1, [1; 10]));
    assert_eq!(
        serial[1..3],
        [(0, idle, serial[0].2); 2],
        "warm, and warm after an unrelated edit"
    );
    for (at, pair) in serial[3..].chunks(2).enumerate() {
        let mut runs = idle;
        runs[at] = 1;
        if KINDS[at] == Kind::Grandchildren {
            runs[9] = 1;
        }
        let [(1, ran, moved), (0, again, kept)] = pair else {
            panic!("{:?}: {pair:?}", KINDS[at]);
        };
        assert_eq!((*ran, *again), (runs, idle), "{:?}", KINDS[at]);
        assert_eq!(moved, kept);
        let previous = serial[2 * at + 2].2;
        assert_ne!(*moved, previous, "{:?} moved the answer", KINDS[at]);
    }
    for count in [0, 1, 2, 8] {
        assert_eq!(transcript(count, true), serial, "{count} workers");
    }
}

#[test]
fn a_handled_refusal_is_the_first_a_serial_loop_meets_and_is_never_kept() {
    let observe = |count: usize, batch: bool| {
        let (home, s) = rigged(
            count,
            |c, gauge| {
                let Gauge::Height(id) = gauge else {
                    panic!("{gauge:?}")
                };
                // Refuses for the rows of height 6 and 7.
                match height(c, *id)? {
                    6 | 7 => Err(worth_query_host::Error::not_found_entity(id.id()).into()),
                    tall => Ok(tall),
                }
            },
            move |c, fan| match each(c, &fan.of, batch) {
                Err(Demanded::Host(ref e)) if e.not_found().is_some() => {
                    let id = e.not_found().unwrap();
                    assert_eq!(Gauge::Height(EntityRef::new(id).unwrap()), fan.of[1]);
                    Ok(0)
                }
                answers => Ok(answers?.iter().sum()),
            },
        );
        let board = Board::new(&s, Runs::default());
        let fan = Fan::batch([0, 8, 9].map(|at| Gauge::Height(board.ids[at])));
        let run = || {
            let ask = || request(&s, |ctx| report(ctx, &fan)).unwrap();
            let (answer, parents) = runs::<_, Report, _>(&home, &s.pin().unwrap(), ask);
            (parents, answer)
        };
        let mut trace = vec![run(), run()];
        apply(
            &s,
            vec![
                AssemblyOp::SetSolidHeight {
                    id: board.ids[8],
                    height: 5,
                },
                AssemblyOp::SetSolidHeight {
                    id: board.ids[9],
                    height: 8,
                },
            ],
        );
        trace.extend([run(), run()]);
        trace
    };
    let serial = observe(0, false);
    assert_eq!(serial, [(1, 0), (1, 0), (1, 22), (0, 22)]);
    for count in [0, 2, 8] {
        assert_eq!(observe(count, true), serial, "{count} workers");
    }
}

#[test]
fn a_parent_is_recorded_alike_in_whatever_order_it_read_its_rows() {
    let logged = |order: &'static [usize]| {
        let disk = RamDisk::new();
        let tallest = move |c: &worth_query_host::Confined<'_, _, Report>, fan: &Fan| {
            (order.iter()).try_fold(0, |sum: u64, &at| match fan.of[at] {
                Gauge::Height(id) => Ok(sum.max(height(c, id)?)),
                Gauge::Child(..)
                | Gauge::Grandchild(..)
                | Gauge::Exists(_)
                | Gauge::Touching(_)
                | Gauge::Key(_) => panic!("{fan:?}"),
            })
        };
        let home = built(
            &disk,
            config(),
            |_, gauge| panic!("asked {gauge:?}"),
            tallest,
        );
        let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let board = Board::new(&s, Runs::default());
        let rows = Fan::batch([0, 8, 9].map(|at| Gauge::Height(board.ids[at])));
        assert_eq!(home.save::<Report>(&s.pin().unwrap(), rows).unwrap(), 9);
        disk.contents(WAL).unwrap()
    };
    let sorted = logged(&[0, 1, 2]);
    assert!(sorted != logged(&[0, 1]), "a missing row would show");
    assert!(logged(&[2, 0, 1, 0, 2]) == sorted);
}

#[test]
fn a_saved_parent_answers_after_a_reopen_without_running_anything() {
    let disk = RamDisk::new();
    let runs = Runs::default();
    let home = super::program::open(&disk, workers(4), &runs);
    let editor = principal(&home, "editor", EDITOR);
    let s = home.session(editor).unwrap();
    let board = Board::new(&s, runs.clone());
    let answer = home
        .save::<Report>(&s.pin().unwrap(), board.fan(true))
        .unwrap();
    assert_eq!(board.runs(), [1; 10]);
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = super::program::open(&disk, workers(4), &runs);
    let s = home.session(editor).unwrap();
    assert_eq!(observe(&home, &s, &board, true), (0, [0; 10], answer));
    // Its children were saved with it, and only the one touched runs.
    board.touch(&s, Kind::Probe);
    let (parents, ran, moved) = observe(&home, &s, &board, true);
    assert_eq!((parents, ran), (1, [0, 0, 0, 0, 0, 1, 0, 0, 0, 0]));
    assert_ne!(moved, answer);
}
