//! A wave belongs to one action attempt. Only observations on the serial
//! path survive a caught refusal, and none of its writes survive.
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use worth_query_ops::OpsCommittedExt;

use super::fixture::{config, open_on, part, principal, Cad, Edit, Part, EDITOR};
use worth_query_host::{Acted, Error, Run, Session, SnapshotRead};
use worth_query_open::{ExecutionRequestPolicy, RamDisk, RamMedia};

fn editors(workers: usize) -> (Session<Cad>, Session<Cad>) {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let home = open_on(RamMedia::new(&RamDisk::new()), config().workers(policy));
    let actor = principal(&home, "writer", EDITOR);
    (home.session(actor).unwrap(), home.session(actor).unwrap())
}

#[derive(Debug)]
enum Refusal {
    Missing(usize),
    Host(Error),
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        Self::Host(error)
    }
}

#[test]
fn caught_refusal_rechecks_only_the_observed_prefix_at_publication() {
    for (changed, attempts) in [(0, 2), (1, 2), (2, 1), (3, 1)] {
        let (editor, other) = editors(2);
        let (rows, _) = editor
            .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
                (0..5)
                    .map(|_| d.insert(part("flag", 0, 0)))
                    .collect::<Result<Vec<_>, _>>()
            })
            .and_then(Acted::executed)
            .unwrap();
        let mut seen = Vec::new();
        let (_, commit) = editor
            .try_act::<_, _, Refusal>(Run::fresh(editor.principal(), Edit {}), |d, _| {
                d.set(rows[4], Part::Y, 8)?;
                let result = d.edit_ordered(
                    &[0, 1, 2],
                    |view, &i| {
                        let x = view.read_field(rows[i], Part::X)?.unwrap();
                        if i == 1 && x == 0 {
                            return Err(Refusal::Missing(i));
                        }
                        Ok(x)
                    },
                    |stage, value| {
                        stage.set(rows[4], Part::Y, value + 10)?;
                        Ok(())
                    },
                );
                match result {
                    Err(Refusal::Missing(1)) => {
                        assert_eq!(d.read_field(rows[4], Part::Y)?, Some(8));
                        seen.push(false);
                    }
                    Ok(()) => seen.push(true),
                    Err(Refusal::Host(e)) => return Err(e.into()),
                    Err(e) => return Err(e),
                }
                if seen.len() == 1 {
                    other
                        .act(Run::fresh(other.principal(), Edit {}), |d, _| {
                            if changed == 3 {
                                d.set(rows[1], Part::Y, 1)
                            } else {
                                d.set(rows[changed], Part::X, 1)
                            }
                        })?
                        .executed()?;
                }
                d.set(rows[4], Part::X, i64::from(*seen.last().unwrap()))?;
                Ok(())
            })
            .unwrap()
            .executed()
            .unwrap();
        assert_eq!(commit.attempts(), attempts);
        assert_eq!(seen.len(), usize::from(attempts));
        let landed = editor.pin().unwrap().view(rows[4]).unwrap();
        assert_eq!(
            (landed.x, landed.y),
            if changed == 1 { (1, 10) } else { (0, 8) }
        );
    }
}

#[test]
fn disjoint_fields_overlap_and_only_reads_of_real_changes_retry() {
    for workers in [1, 2] {
        let (editor, _) = editors(workers);
        let entered = (Mutex::new([0; 3]), Condvar::new());
        let stages = std::cell::RefCell::new(Vec::new());
        let (id, commit) = editor
            .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
                let id = d.insert(part("link", 0, 0))?;
                d.set(id, Part::Y, 3)?;
                d.edit_ordered(
                    &[0_usize, 1, 2],
                    |v, &i| {
                        let value = if i == 2 {
                            v.read_field(id, Part::Y)?
                        } else {
                            v.read_field(id, Part::X)?
                        };
                        let (lock, wake) = &entered;
                        let mut counts = lock.lock().unwrap();
                        counts[i] += 1;
                        wake.notify_all();
                        if workers == 2 && i != 1 && counts[i] == 1 {
                            let (_guard, limit) = wake
                                .wait_timeout_while(counts, Duration::from_secs(5), |counts| {
                                    counts[2 - i] == 0
                                })
                                .unwrap();
                            assert!(!limit.timed_out(), "two evaluations must overlap");
                        }
                        Ok::<_, Error>((i, value.unwrap()))
                    },
                    |stage, (i, value)| {
                        stages.borrow_mut().push((i, value));
                        if i == 0 {
                            stage.set(id, Part::Y, 7)?;
                            stage.set(id, Part::Y, 3)?;
                            stage.set(id, Part::X, 12)?;
                        }
                        if i == 1 {
                            stage.set(id, Part::X, value + 1)?;
                        }
                        Ok(())
                    },
                )?;
                Ok(id)
            })
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(stages.into_inner(), [(0, 0), (1, 12), (2, 3)]);
        assert_eq!(entered.0.into_inner().unwrap(), [1, workers, 1]);
        assert_eq!(commit.attempts(), 1);
        let pin = editor.pin().unwrap();
        assert_eq!(commit.commit(), Some(pin.commit()));
        let row = pin.view(id).unwrap();
        assert_eq!((row.x, row.y), (13, 3));
    }
}

#[test]
fn a_refusal_stales_when_the_accepted_prefix_supplies_the_field() {
    let (editor, _) = editors(2);
    let (id, _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
            let id = d.insert(part("flag", 0, 0))?;
            d.edit_ordered(
                &[false, true],
                |view, &needs_x| {
                    let value = view.read_field(id, Part::X)?.unwrap();
                    if needs_x && value == 0 {
                        return Err(worth_query_host::Error::not_found_entity(id.id()));
                    }
                    Ok(value + 1)
                },
                |stage, n| stage.set(id, Part::X, n),
            )?;
            Ok(id)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(editor.pin().unwrap().view(id).unwrap().x, 2);
}

#[test]
fn caught_stage_failure_restores_reference_edges_home_writes_and_declarations() {
    use super::fixture::{editor_home, text, Order, Stray, Supplier};
    let (_, editor) = editor_home();
    let ((row, order, old, new), _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
            let old = d.insert(Supplier { name: text("old") })?;
            let new = d.insert(Supplier { name: text("new") })?;
            Ok((
                d.insert(part("item", 2, 3))?,
                d.insert(Order { supplier: old })?,
                old,
                new,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let before = editor.pin().unwrap().commit();
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
            let refused = d.edit_ordered(
                &[0, 1, 2],
                |_, &i| Ok(i),
                |s, i| {
                    if i == 0 {
                        s.set(order, Order::SUPPLIER, new)?;
                    }
                    s.set(row, Part::X, 9)?;
                    Err::<(), _>(Refusal::Missing(i))
                },
            );
            assert!(matches!(refused, Err(Refusal::Missing(0))));
            assert_eq!(d.read_field(order, Order::SUPPLIER)?, Some(old));
            assert_eq!(d.read_field(row, Part::X)?, Some(2));
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(editor.pin().unwrap().commit(), before);
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
            d.delete(new)
        })
        .and_then(Acted::executed)
        .unwrap();
    // Stray has a handwritten WritesField impl outside its declaration.
    // A leaked log would fail confinement even though nothing survived.
    for catch in [true, false] {
        let answer = editor
            .act(Run::fresh(editor.principal(), Stray {}), |d, _| {
                let result = d.edit_ordered(
                    &[()],
                    |_, _| Ok(()),
                    |s, ()| {
                        s.set(row, Part::X, 9)?;
                        if catch {
                            return Err(worth_query_host::Error::not_found_entity(row.id()));
                        }
                        Ok(())
                    },
                );
                if catch {
                    assert!(matches!(result, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound));
                } else {
                    result?;
                }
                Ok(())
            })
            .and_then(Acted::executed);
        if catch {
            answer.unwrap();
        } else {
            assert!(matches!(answer, Err(ref e) if e.code() == "HOST_UNDECLARED_WRITE"));
        }
    }
}

#[test]
fn caught_worker_panic_rolls_back_and_still_fences_its_deciding_read() {
    let (editor, other) = editors(2);
    let (input, _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
            d.insert(part("input", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    let mut first = true;
    let (id, commit) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
            let id = d.insert(part("point", 4, 2))?;
            d.edit_ordered::<(), (), Error>(&[], |_, _| unreachable!(), |_, _| unreachable!())?;
            let result = d.edit_ordered(
                &[1, 2],
                |v, &i| {
                    if i == 2 {
                        assert_eq!(v.read_field(input, Part::X)?, Some(1), "worker stopped");
                    }
                    Ok(i)
                },
                |stage, x| stage.set(id, Part::X, x),
            );
            if first {
                assert!(matches!(
                    result.map_err(worth_query_runtime::error_into_inner),
                    Err(worth_query_runtime::ErrorInner::Exec(
                        worth_exec::Error::WorkerPanicked { index: 1 }
                    ))
                ));
                assert_eq!(d.read_field(id, Part::X)?, Some(4));
                first = false;
                other
                    .act(Run::fresh(other.principal(), Edit {}), |d, _| {
                        d.set(input, Part::X, 1)
                    })?
                    .executed()?;
            } else {
                result?;
            }
            Ok(id)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(commit.attempts(), 2);
    assert_eq!(editor.pin().unwrap().view(id).unwrap().x, 2);
}

#[test]
fn a_caught_stage_panic_discards_the_prefix_and_its_write_log() {
    use super::fixture::Stray;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let (editor, _) = editors(2);
    let (row, _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
            d.insert(part("point", 4, 2))
        })
        .and_then(Acted::executed)
        .unwrap();
    let before = editor.pin().unwrap().commit();
    editor
        .act(Run::fresh(row, Stray {}), |d, _| {
            let result = catch_unwind(AssertUnwindSafe(|| {
                d.edit_ordered(
                    &[5, 6],
                    |_, &x| Ok(x),
                    |stage, x| {
                        stage.set(row, Part::X, x)?;
                        assert_ne!(x, 6, "stage stopped");
                        Ok::<_, Error>(())
                    },
                )
            }));
            assert!(result.is_err());
            assert_eq!(d.read_field(row, Part::X)?, Some(4));
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(editor.pin().unwrap().commit(), before);
}

mod conformance;
mod linked;

#[test]
fn hidden_and_withheld_fields_use_the_opening_authority_and_a_grant_forces_retry() {
    use super::fixture::{editor_home, grant, EDITED_ELSEWHERE, VIEWER};
    use worth_query_decl::Ability;
    use worth_query_host::GrantTarget;
    let (home, owner) = editor_home();
    let scope = EDITED_ELSEWHERE[0];
    let ((public, hidden), _) = owner
        .act(Run::fresh(owner.principal(), Edit {}), |d, _| {
            Ok((
                d.insert(part("to", 1, 0))?,
                d.in_scope(scope).insert(part("from", 42, 0))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let actor = principal(&home, "limited", &[Ability::Read, Ability::Write]);
    let editor = home.session(actor).unwrap();
    let mut seen = Vec::new();
    let (_, commit) = editor
        .act(Run::fresh(actor, Edit {}), |d, _| {
            if seen.is_empty() {
                grant(
                    &home,
                    ("read source", actor),
                    VIEWER,
                    GrantTarget::Scope(scope),
                );
            }
            let result = d.edit_ordered(
                &[hidden],
                |v, &row| {
                    assert!(matches!(
                        v.read_field(public, Part::COST),
                        Err(ref e) if e.code() == "HOST_WITHHELD"));
                    Ok(v.read_field(row, Part::X)?.unwrap())
                },
                |s, x| s.set(public, Part::Y, x),
            );
            match result {
                Err(ref __e) if __e.not_found() == Some(hidden.id()) => {
                    seen.push(false);
                    d.set(public, Part::Y, -1)
                }
                Ok(()) => {
                    seen.push(true);
                    Ok(())
                }
                Err(other) => Err(other),
            }
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(seen, [false, true]);
    assert_eq!(commit.attempts(), 2);
    assert_eq!(owner.pin().unwrap().view(public).unwrap().y, 42);
}
