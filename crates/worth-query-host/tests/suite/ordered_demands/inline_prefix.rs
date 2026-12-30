//! A checked batch that starts without helpers must keep its serial prefix.
use std::sync::{mpsc, Mutex};
use std::thread;

use worth_query_host::{CancellationSource, ChargedBytes, Error, Reading, Session};

use super::program::{
    assembly, edit, region, report, request, solid, workers, Areas, Assembly, Measure, Report,
    Solid,
};
use crate::suite::fixture::budget;

/// Occupy the second slot before the batch opens. Joining the other
/// admitted job inside item zero witnesses the return of its slot.
fn with_sibling<T>(
    session: &Session<Assembly>,
    parallel: bool,
    run: impl FnOnce(&(dyn Fn() + Sync)) -> T,
) -> T {
    if !parallel {
        return run(&|| {});
    }
    thread::scope(|scope| {
        let (ready, started) = mpsc::channel();
        let (finish, released) = mpsc::channel();
        let sibling = scope.spawn(move || {
            request(session, |_| {
                ready.send(()).unwrap();
                let _ = released.recv();
                Ok(())
            })
            .unwrap();
        });
        started.recv().unwrap();
        let slot = Mutex::new(Some((finish, sibling)));
        let result = run(&|| {
            let (finish, sibling) = slot.lock().unwrap().take().unwrap();
            finish.send(()).unwrap();
            sibling.join().unwrap();
        });
        assert!(slot.into_inner().unwrap().is_none());
        result
    })
}

#[test]
fn a_probe_after_an_inline_prefix_sees_the_preceding_move() {
    let run = |count| {
        let (_home, s) = assembly(workers(count));
        let row = edit(&s, |d| d.insert(solid(50., 9)));
        with_sibling(&s, count != 0, |release| {
            edit(&s, |d| {
                d.edit_ordered(
                    &[0, 1, 2],
                    |view, &item| {
                        if item == 0 {
                            release();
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
fn a_shared_reading_paid_in_the_inline_prefix_is_charged_once() {
    let run = |count| {
        let (_home, s) = assembly(workers(count));
        let job = s
            .compute_job(budget(4, 1 << 20), CancellationSource::new().token())
            .unwrap();
        with_sibling(&s, count != 0, |release| {
            job.run(|ctx| {
                Ok(ctx.produce::<Report>(report(), |c, work| {
                    let values = c.produce_ordered::<Measure, _>(
                        work,
                        &[[3u8], [1], [3]],
                        |key| Reading::for_rows(key, &[]),
                        |_, child, key| {
                            let units = u64::from(key[0]);
                            child.charge(units, ChargedBytes::new(units))?;
                            if units == 3 {
                                release();
                            }
                            Ok(units)
                        },
                    )?;
                    Ok(values.into_iter().sum())
                })?)
            })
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
        (7, 4, 4, 3)
    );
    assert_eq!(run(2), serial);
}
