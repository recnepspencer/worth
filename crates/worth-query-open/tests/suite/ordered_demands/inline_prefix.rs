//! A checked batch that starts without helpers must keep its serial prefix.
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use worth_query_host::{ChargedBytes, Error, Session, SnapshotRead};

use super::program::{
    assembly, edit, job, region, report, request, rigged, solid, summed, workers, Areas, Assembly,
    Fan, Gauge, Measure, Solid,
};
use crate::suite::fixture::answered;

/// An installed recipe can signal the sibling from any worker. The reply
/// comes only after its admitted job returns and gives up the second slot.
#[derive(Default)]
struct Sibling {
    slot: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}

impl Sibling {
    fn during<T>(&self, session: &Session<Assembly>, parallel: bool, run: impl FnOnce() -> T) -> T {
        if !parallel {
            return run();
        }
        thread::scope(|scope| {
            let (ready, started) = mpsc::channel();
            let (finish, released) = mpsc::channel();
            let (done, returned) = mpsc::channel();
            scope.spawn(move || {
                request(session, |_| {
                    ready.send(()).unwrap();
                    let _ = released.recv();
                    Ok(())
                })
                .unwrap();
                let _ = done.send(());
            });
            started.recv().unwrap();
            *self.slot.lock().unwrap() = Some((finish, returned));
            // Close the channel before the scope joins even on failure.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
            let released = self.slot.lock().unwrap().take().is_none();
            match result {
                Ok(value) => {
                    assert!(released);
                    value
                }
                Err(payload) => std::panic::resume_unwind(payload),
            }
        })
    }

    fn release(&self) {
        if let Some((finish, returned)) = self.slot.lock().unwrap().take() {
            finish.send(()).unwrap();
            returned.recv().unwrap();
        }
    }
}

#[test]
fn a_probe_after_an_inline_prefix_sees_the_preceding_move() {
    let run = |count| {
        let (_home, s) = assembly(workers(count));
        let row = edit(&s, |d| d.insert(solid(50., 9)));
        let sibling = Sibling::default();
        sibling.during(&s, count != 0, || {
            edit(&s, |d| {
                d.edit_ordered(
                    &[0, 1, 2],
                    |view, &item| {
                        if item == 0 {
                            sibling.release();
                        }
                        let hits = if item == 2 {
                            view.probe::<Areas>(&region())?.len()
                        } else {
                            0
                        };
                        Ok::<_, Error>((item, hits))
                    },
                    |stage, (item, hits)| match item {
                        0 => Ok(()),
                        1 => stage.set(row, Solid::AREA, solid(0., 9).area),
                        _ => stage.set(row, Solid::HEIGHT, i64::try_from(hits).unwrap()),
                    },
                )
            });
        });
        let pin = s.pin().unwrap();
        (
            pin.probe::<Areas>(&region()).unwrap().len(),
            pin.view(row).unwrap().height,
        )
    };
    let serial = run(0);
    assert_eq!(serial, (1, 1));
    assert_eq!(run(2), serial);
}

#[test]
fn a_shared_question_paid_in_the_inline_prefix_is_charged_once() {
    let run = |count| {
        let sibling = Arc::new(Sibling::default());
        let held = sibling.clone();
        let (_home, s) = rigged(
            count,
            move |c, gauge| {
                // ask_each coalesces duplicate keys. Keep three distinct pieces
                // and have the last one ask for the first answer again.
                match gauge {
                    Gauge::Key(2) => Ok(answered(c.ask::<Measure>(&Gauge::Key(3))?)),
                    Gauge::Key(key) => c.with_work(|_, work| {
                        let units = u64::from(*key);
                        work.charge(units, ChargedBytes::new(units))?;
                        if units == 3 {
                            held.release();
                        }
                        Ok(units)
                    }),
                    Gauge::Child(..)
                    | Gauge::Grandchild(..)
                    | Gauge::Height(_)
                    | Gauge::Exists(_)
                    | Gauge::Touching(_) => panic!("unexpected question"),
                }
            },
            summed,
        );
        // One unit per recipe (parent and three children), plus 3 + 1.
        sibling.during(&s, count != 0, || {
            job(&s, 8)
                .run(|ctx| report(ctx, &Fan::keys([3, 1, 2])))
                .map_err(|e| e.interruption())
        })
    };
    let serial = run(0);
    let (answer, ledger) = serial.as_ref().unwrap();
    assert_eq!(
        (
            *answer,
            ledger.work_units(),
            ledger.charged_bytes().get(),
            ledger.span_units()
        ),
        (7, 8, 4, 5)
    );
    assert_eq!(run(2), serial);
}
