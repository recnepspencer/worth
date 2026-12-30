//! What a parent records and what invalidates it do not depend on how many
//! workers ran its children, nor on the order they finished in.
use crate::suite::one_job::PersistOnce;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use worth_query_host::{Demanded, Error, RamDisk, Reading};

use super::program::{
    assembly, edit, height, open, report, request, workers, Audit, Board, By, Contact, Kind,
    Measure, Report, KINDS,
};
use crate::suite::fixture::{principal, EDITOR};

const WAL: &str = "wal/0000000000000001.wal";

/// Releases positions in reverse, so the last demand finishes first.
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
        assert!(!late.timed_out(), "demand {at} ran without the later ones");
        drop(done);
    }

    fn finish(&self) {
        *self.done.lock().unwrap() += 1;
        self.moved.notify_all();
    }
}

#[derive(Clone, Copy)]
enum Order {
    Loop,
    Batch,
    /// As a batch whose children finish last to first.
    Reversed,
    /// As a loop that supplies its last child's answer without demanding it.
    Short,
}

/// Every byte the home logged after one parent persisted its evidence.
fn logged(count: usize, order: Order) -> Vec<u8> {
    let disk = RamDisk::new();
    let home = open(&disk, workers(count));
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let mut board = Board::new(&s);
    if let Order::Short = order {
        board.demands.pop();
    }
    let backwards = Backwards::default();
    let before = disk.contents(WAL).unwrap();
    // A typed parent publishes nothing for its children, so its own row is
    // the only write, whatever order they ran in.
    request(&s, |ctx| {
        let work = ctx.work();
        let answer = home.produce_persisted::<Audit>(ctx, report(), |c, _| {
            match order {
                Order::Loop => Ok(board.fan(c, By::Loop(work))?),
                // The same answer, so only the evidence can differ.
                Order::Short => Ok(board.fan(c, By::Loop(work))? * 100 + 67),
                Order::Batch => Ok(board.fan(c, By::Batch(work))?),
                Order::Reversed => {
                    let answers = c.produce_ordered::<Measure, _>(
                        work,
                        &board.demands,
                        |d| d.reading(),
                        |c, work, d| {
                            backwards.wait_for_later(d.at, board.demands.len());
                            let answer = board.child(c, work, d);
                            backwards.finish();
                            Ok(answer?)
                        },
                    );
                    let answers = answers.map_err(Demanded::widen)?;
                    Ok(answers.into_iter().fold(0, |sum, next| sum * 100 + next))
                }
            }
        });
        answer.map_err(|refusal| match refusal {
            Demanded::Host(error) => error,
            Demanded::Refused(_) | Demanded::Stopped(_) => panic!("{refusal:?}"),
        })
    })
    .unwrap();
    let after = disk.contents(WAL).unwrap();
    assert!(after.len() > before.len(), "the evidence was persisted");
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
    let (_home, s) = assembly(workers(count));
    let board = Board::new(&s);
    let observe = || {
        let mut parents = 0;
        let answer = request(&s, |ctx| {
            let by = match batch {
                true => By::Batch(ctx.work()),
                false => By::Loop(ctx.work()),
            };
            Ok(ctx.produce::<Report>(report(), |c, _| {
                parents += 1;
                Ok(board.fan(c, by)?)
            })?)
        })
        .unwrap();
        (parents, board.runs(), answer)
    };
    let mut seen = vec![observe(), observe()];
    edit(&s, |d| {
        d.relate::<Contact>(board.ids[10], board.ids[11])?;
        d.insert(super::program::solid(50., 9))
    });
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
fn a_handled_refusal_rests_on_the_demands_a_serial_loop_reaches_and_no_later_one() {
    let observe = |count: usize, batch: bool| {
        let (_home, s) = assembly(workers(count));
        let board = Board::new(&s);
        let ids = [board.ids[0], board.ids[8], board.ids[9]];
        let rows = ids.map(|id| [id.id()]);
        let mut trace = Vec::new();
        let mut run = || {
            let mut parents = 0;
            let answer = request(&s, |ctx| {
                let work = ctx.work();
                Ok(ctx.produce::<Report>(report(), |c, _| {
                    parents += 1;
                    let one = |c: &worth_query_host::Confined<'_, _>, at: &usize| {
                        // The second demand refuses until its row is edited.
                        match height(c, ids[*at])? {
                            6 => Err(Error::NotFound(ids[*at].id())),
                            tall => Ok(tall),
                        }
                    };
                    let answers = match batch {
                        true => c.produce_ordered::<Measure, _>(
                            work,
                            &[0, 1, 2],
                            |&at| Reading::for_rows(b"child", &rows[at]),
                            |c, _, at| Ok(one(c, at)?),
                        ),
                        false => [0, 1, 2]
                            .iter()
                            .map(|at| {
                                let reading = Reading::for_rows(b"child", &rows[*at]);
                                c.produce::<Measure>(reading, |c, _| Ok(one(c, at)?))
                            })
                            .collect(),
                    };
                    match answers {
                        Err(Demanded::Host(Error::NotFound(id))) => {
                            assert_eq!(id, ids[1].id(), "the first refusal in demand order");
                            Ok(0)
                        }
                        other => Ok(other?.into_iter().sum()),
                    }
                })?)
            })
            .unwrap();
            trace.push((parents, answer));
        };
        run();
        run();
        // Past the refusal, so no serial loop would have read it.
        board.touch(&s, Kind::Grandchildren);
        run();
        board.touch(&s, Kind::Row);
        run();
        edit(&s, |d| d.set(ids[1], super::program::Solid::HEIGHT, 5));
        run();
        trace
    };
    let serial = observe(0, false);
    assert_eq!(serial, [(1, 0), (0, 0), (0, 0), (1, 0), (1, 21)]);
    for count in [0, 2, 8] {
        assert_eq!(observe(count, true), serial, "{count} workers");
    }
}

#[test]
fn a_parent_is_recorded_alike_however_its_rows_are_listed() {
    let logged = |order: &[usize]| {
        let disk = RamDisk::new();
        let home = open(&disk, workers(0));
        let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let board = Board::new(&s);
        let rows: Vec<_> = order.iter().map(|&at| board.ids[at].id()).collect();
        let sum = home
            .save::<Report>(&s.pin().unwrap(), Reading::for_rows(b"r", &rows), |c, _| {
                (order.iter()).try_fold(0, |sum, &at| Ok(sum.max(height(c, board.ids[at])?)))
            })
            .unwrap();
        assert_eq!(sum, 9);
        disk.contents(WAL).unwrap()
    };
    let sorted = logged(&[0, 8, 9]);
    assert!(sorted != logged(&[0, 8]), "a missing row would show");
    assert!(logged(&[9, 0, 8, 0, 9]) == sorted);
}
