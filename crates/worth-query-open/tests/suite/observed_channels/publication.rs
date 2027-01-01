//! Interleave changes inside the action, after its transaction opened.
use std::sync::atomic::Ordering;
use std::time::Duration;
use worth_query_host::{Error, GrantTarget};
use worth_query_ops::{OpsSessionExt, ReportStatus};

use super::{health, Assign, AssignOp, Label, World, KEYED};
use crate::suite::fixture::{text, SCOPE};

#[test]
fn a_draft_cannot_disclose_reports_arriving_after_read_revocation() {
    let w = World::new();
    {
        let home = w.home.clone();
        let worker_id = w.worker.principal();
        *w.hooks.on_after_require.lock().unwrap() = Some(Box::new(move || {
            home.govern(|tx| {
                tx.revoke(
                    GrantTarget::Scope(SCOPE),
                    worth_query_host::grant_named(b"planner"),
                )
            })?;
            home.session(worker_id)?.report(1, health(20))?;
            Ok(())
        }));
    }
    let result = w.planner.act(Assign {
        op: AssignOp::RequireHealth {
            subject_bytes: w.row.id().to_le_bytes(),
            run_hook_before: true,
            run_hook_after: false,
        },
    });
    *w.hooks.on_after_require.lock().unwrap() = None;
    assert!(
        !w.hooks.saw_disclosed.load(Ordering::SeqCst),
        "a refusal at commit would be too late"
    );
    // Absent under the authority that stands now, or withheld whole on the
    // authority the attempt was decided under: never the decision.
    assert!(
        matches!(result, Err(ref e) if e.code()=="HOST_RELEASE_UNAVAILABLE")
            || matches!(result, Err(ref e) if e.not_found().is_some()),
        "{result:?}"
    );
}

#[test]
fn even_an_action_without_writes_must_not_return_an_expired_decision() {
    let w = World::new();
    w.worker.report(1, health(20)).unwrap();
    {
        let clock = w.clock.clone();
        *w.hooks.on_after_require.lock().unwrap() = Some(Box::new(move || {
            clock.advance(Duration::from_micros(15_000_000)).unwrap();
            Ok(())
        }));
    }
    let result = w.planner.act(Assign {
        op: AssignOp::RequireHealth {
            subject_bytes: w.row.id().to_le_bytes(),
            run_hook_before: false,
            run_hook_after: true,
        },
    });
    *w.hooks.on_after_require.lock().unwrap() = None;
    assert!(
        matches!(result, Err(ref e) if e.code() == "HOST_OBSERVATION_UNAVAILABLE"),
        "{result:?}"
    );
}

#[test]
fn missing_expired_and_superseded_inputs_cannot_publish_a_decision() {
    let w = World::new();
    let unavailable = |answer: Result<_, Error>| {
        assert!(
            matches!(answer, Err(ref e) if e.code() == "HOST_OBSERVATION_UNAVAILABLE"),
            "{answer:?}"
        )
    };
    unavailable(w.assign(None, Some(Box::new(|| panic!("absent")))));
    w.worker.report(1, health(30)).unwrap();
    {
        let clock = w.clock.clone();
        unavailable(w.assign(
            None,
            Some(Box::new(move || {
                clock.advance(Duration::from_micros(15_000_000)).unwrap();
                Ok(())
            })),
        ));
    }
    unavailable(w.assign(None, Some(Box::new(|| panic!("stale")))));
    w.worker.report(2, health(31)).unwrap();
    // The bytes and deadline are identical. Only the revision changes.
    {
        let home = w.home.clone();
        let worker_id = w.worker.principal();
        unavailable(w.assign(
            KEYED,
            Some(Box::new(move || {
                assert_eq!(
                    home.session(worker_id)?.report(3, health(31))?,
                    ReportStatus::Accepted
                );
                Ok(())
            })),
        ));
    }
    assert_eq!(w.planner.pin().unwrap().row(w.row).unwrap().allocated, 0);
    let home = w.home.clone();
    let worker_id = w.worker.principal();
    let (_, committed) = w
        .assign(
            KEYED,
            Some(Box::new(move || {
                assert_eq!(
                    home.session(worker_id)?.report(3, health(31))?,
                    ReportStatus::Duplicate
                );
                Ok(())
            })),
        )
        .unwrap();
    assert_eq!(committed.lsn(), w.placed + 1);
}

#[test]
fn all_dependencies_must_hold_even_when_read_more_than_once() {
    let w = World::new();
    w.worker.report(1, health(30)).unwrap();
    w.worker.report(1, Label(text("a"))).unwrap();
    {
        let clock = w.clock.clone();
        *w.hooks.on_after_require.lock().unwrap() = Some(Box::new(move || {
            clock.advance(Duration::from_micros(10)).unwrap();
            Ok(())
        }));
    }
    let answer = w.planner.act(Assign {
        op: AssignOp::CheckLabelAndHealth { row: w.row },
    });
    *w.hooks.on_after_require.lock().unwrap() = None;
    assert!(matches!(answer, Err(ref e) if e.code() == "HOST_OBSERVATION_UNAVAILABLE"));
    assert_eq!(w.planner.pin().unwrap().row(w.row).unwrap().allocated, 0);
}

#[test]
fn a_zero_write_preview_refuses_an_expired_or_superseded_observation_as_its_commit_does() {
    let w = World::new();
    let previewed = |after: Option<Box<dyn FnMut() -> Result<(), Error> + Send>>| {
        let run_hook_after = after.is_some();
        *w.hooks.on_after_require.lock().unwrap() = after;
        let res = w
            .planner
            .with(Assign {
                op: AssignOp::RequireHealth {
                    subject_bytes: w.row.id().to_le_bytes(),
                    run_hook_before: false,
                    run_hook_after,
                },
            })
            .and_then(|staged| {
                staged.into_inspected(|_, _| {
                    Ok(w.hooks
                        .observed
                        .lock()
                        .unwrap()
                        .as_ref()
                        .unwrap()
                        .free_millis)
                })
            });
        *w.hooks.on_after_require.lock().unwrap() = None;
        res
    };
    let acted = |after: Option<Box<dyn FnMut() -> Result<(), Error> + Send>>| {
        let run_hook_after = after.is_some();
        *w.hooks.on_after_require.lock().unwrap() = after;
        let res = w
            .planner
            .act(Assign {
                op: AssignOp::RequireHealth {
                    subject_bytes: w.row.id().to_le_bytes(),
                    run_hook_before: false,
                    run_hook_after,
                },
            })
            .map(drop)
            .map_err(Error::from);
        *w.hooks.on_after_require.lock().unwrap() = None;
        res
    };
    let unavailable = |answer: Result<(), Error>| {
        assert!(
            matches!(answer, Err(ref e) if e.code() == "HOST_OBSERVATION_UNAVAILABLE"),
            "{answer:?}"
        );
    };
    w.worker.report(1, health(20)).unwrap();
    assert_eq!(previewed(None).unwrap(), 20);
    for (sequence, refused) in [(2, true), (3, false)] {
        let home = w.home.clone();
        let worker_id = w.worker.principal();
        let supersede: Box<dyn FnMut() -> Result<(), Error> + Send> = Box::new(move || {
            home.session(worker_id)?.report(sequence, health(21))?;
            Ok(())
        });
        match refused {
            true => unavailable(previewed(Some(supersede)).map(drop)),
            false => unavailable(acted(Some(supersede))),
        }
    }
    let clock = w.clock.clone();
    unavailable(
        previewed(Some(Box::new(move || {
            clock.advance(Duration::from_micros(15_000_000)).unwrap();
            Ok(())
        })))
        .map(drop),
    );
    w.worker.report(4, health(22)).unwrap();
    let clock = w.clock.clone();
    unavailable(acted(Some(Box::new(move || {
        clock.advance(Duration::from_micros(15_000_000)).unwrap();
        Ok(())
    }))));
}
