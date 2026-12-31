//! A volatile decision remains subject to both entry and row disclosure
//! until publication, even when it has no durable writes.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::{OpsDraftAdvancedExt, OpsSessionExt};

use worth_query_decl::{Ability, Rights, Timestamp};
use worth_query_host::{Acted, Error, Grant, GrantTarget, Run, SnapshotRead, MAIN};
use worth_query_open::{Clock, ManualClock};
use worth_value::MonotonicInstant;

use super::{health, Assign, Health, Worker, World, KEYED};
use crate::suite::fixture::{clock, SCOPE};

#[test]
fn no_op_decisions_revalidate_home_and_branch_reads() {
    for run in [None, KEYED] {
        for change in ["scope", "entry", "reader", "reporter", "subject"] {
            let w = World::new();
            w.worker.report(1, health(20)).unwrap();
            let g = worth_query_ops::OpsHome::new(&w.home).governance();
            let mut changed = false;
            let answer = w.planner.act(
                {
                    let request = Run::fresh(w.row, Assign {});
                    match run {
                        Some(key) => request.with_request_key(key),
                        None => request,
                    }
                },
                |d, _| {
                    let input = d.require_fresh::<Health>(w.row.id())?;
                    assert!(!changed);
                    match change {
                        "scope" => w
                            .home
                            .govern(|tx| {
                                tx.revoke(
                                    GrantTarget::Scope(SCOPE),
                                    worth_query_host::grant_named(b"planner"),
                                )
                            })
                            .map(|_| ())?,
                        "entry" => w
                            .home
                            .govern(|tx| {
                                tx.revoke(
                                    GrantTarget::Branch(MAIN),
                                    worth_query_host::grant_named(b"planner@main"),
                                )
                            })
                            .map(|_| ())?,
                        "reader" => g.deactivate_principal(w.planner.principal())?,
                        "reporter" => g.deactivate_principal(w.worker.principal())?,
                        "subject" => {
                            w.planner
                                .act(Run::fresh(w.row, Assign {}), |other, _| other.delete(w.row))
                                .and_then(Acted::executed)?;
                        }
                        _ => unreachable!(),
                    }
                    changed = true;
                    Ok(input)
                },
            );
            assert!(changed, "{change}: {answer:?}");
            if change == "reporter" {
                assert!(
                    matches!(answer, Err(ref e) if e.code() == "HOST_OBSERVATION_UNAVAILABLE"),
                    "{answer:?}"
                );
            } else {
                assert!(
                    refused_or_withheld(&answer, w.row.id()),
                    "{change}: {answer:?}"
                );
            }
        }
    }
}

/// A decision whose authority moved under it answers one of two ways,
/// whichever the publication race decides: rerun under the authority that
/// stands now, which no longer sees `row`, or withheld whole on the
/// authority it was decided under. Never the decision itself.
fn refused_or_withheld<R>(answer: &Result<Acted<R>, Error>, row: worth_id::EntityId) -> bool {
    matches!(answer, Err(e) if e.not_found() == Some(row)) || matches!(answer, Ok(Acted::Withheld))
}

/// After arming, allow exactly the account and seal samples through
/// before the authority window closes. The report itself has 14s left.
struct SealClock {
    time: Arc<ManualClock>,
    remaining: AtomicUsize,
}

impl Clock for SealClock {
    fn monotonic(&self) -> MonotonicInstant {
        self.time.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        if self
            .remaining
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            == Ok(1)
        {
            self.time.advance(Duration::from_secs(1))?;
        }
        self.time.wall()
    }
}

fn limit(w: &World, ability: Ability) {
    let (target, prior, keep) = if ability == Ability::Enter {
        (GrantTarget::Branch(MAIN), "planner@main", Ability::Commit)
    } else {
        (GrantTarget::Scope(SCOPE), "planner", Ability::Write)
    };
    w.home
        .govern(|tx| tx.revoke(target, worth_query_host::grant_named(prior.as_bytes())))
        .unwrap();
    let allow = |id, right| {
        Grant::allow(
            worth_query_host::grant_named(id),
            w.planner.principal(),
            Rights::of(&[right]),
            target,
        )
    };
    w.home
        .govern(|tx| tx.grant(&allow(b"permanent", keep)))
        .unwrap();
    w.home
        .govern(|tx| {
            tx.grant(
                &allow(b"temporary", ability).expiring_at(Timestamp::from_unix_micros(2_000_000)),
            )
        })
        .unwrap();
}

fn expiring(
    ability: Ability,
    after_seal: bool,
    run: Option<worth_query_host::RunKey>,
    write: bool,
) {
    let timer = Arc::new(SealClock {
        time: clock(),
        remaining: AtomicUsize::new(0),
    });
    let w = World::with_clock(timer.time.clone(), timer.clone());
    limit(&w, ability);
    w.worker.report(1, health(12)).unwrap();
    let mut read = false;
    let answer = w.planner.act(
        {
            let request = Run::fresh(w.row, Assign {});
            match run {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |d, _| {
            let report = d.require_fresh::<Health>(w.row.id())?;
            if write {
                d.set(w.row, Worker::ALLOCATED, report.free_millis)?;
            }
            assert!(!read);
            read = true;
            if after_seal {
                timer.remaining.store(3, Ordering::SeqCst);
            } else {
                w.wait(1_000_000);
            }
            Ok(report)
        },
    );
    assert!(read, "{ability:?}: {answer:?}");
    assert_eq!(timer.remaining.load(Ordering::SeqCst), 0);
    if after_seal {
        // Refused at publication, or that refusal withheld since the window
        // it was decided under has closed: never the decision.
        assert!(
            matches!(answer, Ok(Acted::Withheld))
                || matches!(answer, Err(ref e) if e.code() == "HOST_OBSERVATION_UNAVAILABLE"),
            "{ability:?}: {answer:?}"
        );
    } else {
        assert!(
            refused_or_withheld(&answer, w.row.id()),
            "{ability:?}: {answer:?}"
        );
    }
    // Restore the right and verify that no mutation or keyed receipt landed.
    w.home
        .govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"restore"),
                w.planner.principal(),
                Rights::of(&[ability]),
                if ability == Ability::Enter {
                    GrantTarget::Branch(MAIN)
                } else {
                    GrantTarget::Scope(SCOPE)
                },
            ))
        })
        .unwrap();
    assert_eq!(w.planner.pin().unwrap().row(w.row).unwrap().allocated, 0);
    w.assign(run, || {}).and_then(Acted::executed).unwrap();
}

#[test]
fn enter_and_read_must_cover_both_seal_and_publication() {
    for ability in [Ability::Enter, Ability::Read] {
        for after_seal in [false, true] {
            for run in [None, KEYED] {
                for write in [false, true] {
                    expiring(ability, after_seal, run, write);
                }
            }
        }
    }
}
