//! A checked batch that starts without helpers must keep its serial prefix.
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use worth_query_host::{ChargedBytes, Session, SnapshotRead};

use super::program::{
    apply, assembly_with_hooks, f, job, region, report, request, rigged, summed, workers, Areas,
    Assembly, AssemblyHooks, AssemblyOp, Fan, Gauge, Measure,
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
        let sibling = Arc::new(Sibling::default());
        let hooks = AssemblyHooks::default();
        let sib = sibling.clone();
        *hooks.on_inline_prefix.lock().unwrap() = Some(Box::new(move || sib.release()));
        let (_home, s) = assembly_with_hooks(workers(count), hooks);
        let row = apply(
            &s,
            vec![AssemblyOp::InsertSolid {
                scope: None,
                x: f(50.),
                height: 9,
            }],
        )[0];
        sibling.during(&s, count != 0, || {
            apply(&s, vec![AssemblyOp::InlinePrefixProbe { row }]);
        });
        let pin = s.pin().unwrap();
        (
            pin.probe::<Areas>(region()).unwrap().len(),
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
