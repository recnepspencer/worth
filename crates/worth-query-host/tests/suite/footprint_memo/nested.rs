//! A parent's direct reading names no part. Only the child's evidence
//! can move it, even after the child or the entire resident store is gone.
use super::{parts, Cad, Edit, Part, PartCount};
use crate::suite::fixture::{config, editor_home, open_on, principal, SeenSize, EDITOR};
use crate::suite::fixture::{PartAudit, TurnedDown};
use crate::suite::one_job::{DemandOnce, PersistOnce};
use crate::suite::posture_isolation::{drive, refile};
use std::sync::{mpsc, Barrier};
use std::thread;
use std::time::Duration;
use worth_query_decl::{EntityRef, NoRefusal};
use worth_query_host::{
    Ability, Acted, Confined, Demanded, Error, ExecutionStop, Grant, GrantTarget, MemoBudget,
    RamDisk, RamMedia, Reading, Rights, Run, Session, Stop, Work,
};

fn change(editor: &Session<Cad>, part: EntityRef<Part>, x: i64) {
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(part, Part::X, x)
        })
        .and_then(Acted::executed)
        .unwrap();
}

fn parent() -> Reading<'static> {
    Reading::for_rows(b"parent", &[])
}

#[test]
fn a_grandchild_moves_the_parent_after_miss_hit_or_eviction() {
    for (warm, capacity) in [(false, 4), (true, 4), (false, 1)] {
        let home = open_on(
            RamMedia::new(&RamDisk::new()),
            config().memo_budget(MemoBudget::entries(capacity.try_into().unwrap())),
        );
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let part = parts(&editor, 1)[0];
        let ids = [part.id()];
        let leaf = Reading::for_rows(b"leaf", &ids);
        let middle = Reading::for_rows(b"middle", &[]);
        let read = |c: &Confined<'_, Cad>, _: &Work| {
            c.produce::<PartCount>(leaf, |r, _| Ok(r.view(part)?.x as u64))
        };
        if warm {
            editor
                .pin()
                .unwrap()
                .ask_once::<PartCount>(middle, read)
                .unwrap();
        }
        let before = home.memo_stats().unwrap();
        let run = || {
            editor
                .pin()
                .unwrap()
                .ask_once::<PartCount>(parent(), |c, _| c.produce::<PartCount>(middle, read))
                .unwrap()
        };
        assert_eq!(run(), 0);
        let after = home.memo_stats().unwrap();
        assert_eq!(after.hits - before.hits, u64::from(warm));
        assert_eq!(after.evictions, if capacity == 1 { 2 } else { 0 });
        assert_eq!(run(), 0);
        assert_eq!(home.memo_stats().unwrap().misses, after.misses);
        change(&editor, part, 42);
        assert_eq!(run(), 42);
    }
}

#[test]
fn a_handled_child_refusal_preserves_the_reads_behind_the_fallback() {
    let (home, editor) = editor_home();
    let part = parts(&editor, 1)[0];
    let run = || {
        home.save::<PartCount>(&editor.pin().unwrap(), parent(), |p, _| {
            let child =
                p.produce::<PartCount>(Reading::for_rows(b"child", &[part.id()]), |c, _| {
                    if c.view(part)?.x == 0 {
                        Err(Error::NotFound(part.id()).into())
                    } else {
                        Ok(22)
                    }
                });
            match child {
                Err(Demanded::Host(Error::NotFound(_))) => Ok(11),
                other => other,
            }
        })
        .unwrap()
    };
    assert_eq!(run(), 11);
    let before = home.memo_stats().unwrap();
    assert_eq!(run(), 11);
    assert_eq!(home.memo_stats().unwrap().misses, before.misses);
    change(&editor, part, 1);
    assert_eq!(run(), 22);
}

#[test]
fn durable_children_and_their_parents_survive_reopen_and_track_edits() {
    let disk = RamDisk::new();
    let open = || open_on(RamMedia::new(&disk), config());
    let home = open();
    let actor = principal(&home, "editor", EDITOR);
    let part = parts(&home.session(actor).unwrap(), 1)[0];
    let ids = [part.id()];
    let leaf = Reading::for_rows(b"leaf", &ids);
    let pin = home.session(actor).unwrap().pin().unwrap();
    home.save::<PartCount>(&pin, parent(), |c, _| {
        c.produce::<PartCount>(leaf, |r, _| Ok(r.view(part)?.x as u64))
    })
    .unwrap();
    drop(pin);
    home.close().unwrap();
    drop(home);
    let home = open();
    let pin = home.session(actor).unwrap().pin().unwrap();
    let second = Reading::for_rows(b"second-parent", &[]);
    let hit = home
        .save::<PartCount>(&pin, second, |c, _| {
            c.produce::<PartCount>(leaf, |_, _| panic!("child did not persist"))
        })
        .unwrap();
    assert_eq!(hit, 0);
    drop(pin);
    home.close().unwrap();
    drop(home);
    let home = open();
    let editor = home.session(actor).unwrap();
    for key in [parent(), second] {
        assert_eq!(
            home.save::<PartCount>(&editor.pin().unwrap(), key, |_, _| panic!(
                "lost durable parent"
            ))
            .unwrap(),
            0
        );
    }
    change(&editor, part, 8);
    for key in [parent(), second] {
        let answer = home
            .save::<PartCount>(&editor.pin().unwrap(), key, |c, _| {
                c.produce::<PartCount>(leaf, |r, _| Ok(r.view(part)?.x as u64))
            })
            .unwrap();
        assert_eq!(answer, 8);
    }
}

#[test]
fn shared_child_carries_its_grandchild_into_a_waiting_parent() {
    let (home, editor) = editor_home();
    let part = parts(&editor, 1)[0];
    let pin = editor.pin().unwrap();
    let start = Barrier::new(2);
    let (tx, rx) = mpsc::channel();
    let child = Reading::for_rows(b"shared", &[]);
    let leaf = |c: &Confined<'_, Cad>, _: &Work| {
        c.produce::<PartCount>(Reading::for_rows(b"leaf", &[part.id()]), |r, _| {
            Ok(r.view(part)?.x as u64)
        })
    };
    thread::scope(|s| {
        s.spawn(|| {
            let answer = pin.ask_once::<PartCount>(parent(), |p, _| {
                start.wait();
                p.produce::<PartCount>(child, |_, _| panic!("duplicate child"))
            });
            tx.send(answer).unwrap();
        });
        pin.ask_once::<PartCount>(child, |c, work| {
            start.wait();
            assert!(matches!(
                rx.recv_timeout(Duration::from_millis(100)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ));
            leaf(c, work)
        })
        .unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap(),
            0
        );
    });
    assert_eq!(home.memo_stats().unwrap().hits, 1);
    change(&editor, part, 7);
    let answer = editor
        .pin()
        .unwrap()
        .ask_once::<PartCount>(parent(), |p, _| p.produce::<PartCount>(child, leaf))
        .unwrap();
    assert_eq!(answer, 7);
}

#[test]
fn a_temporary_grant_must_survive_the_parent_handoff_even_on_a_child_hit() {
    for warm in [false, true] {
        let (home, editor, reader, (first, second, doc)) = drive();
        refile(&editor, doc, (first, second));
        let pin = reader.pin().unwrap();
        assert!(!pin.exists(doc).unwrap());
        let rows = [doc.id()];
        let child = Reading::for_rows(b"child", &rows);
        let result = home.save::<SeenSize>(&pin, parent(), |p, _| {
            let governance = home.governance();
            let id = governance.grant_id(b"short");
            let target = GrantTarget::Entity(second.id());
            governance.grant(&Grant::allow(
                id,
                reader.principal(),
                Rights::of(&[Ability::Read]),
                target,
            ))?;
            if warm {
                // Another thread warms the child from a separate pin.
                thread::scope(|s| {
                    s.spawn(|| {
                        home.save::<SeenSize>(&reader.pin()?, child, |r, _| Ok(r.row(doc)?.size))
                    })
                    .join()
                    .unwrap()
                })?;
            }
            let size = p.produce::<SeenSize>(child, |r, _| {
                assert!(!warm);
                Ok(r.row(doc)?.size)
            })?;
            assert_eq!(size, 7);
            governance.revoke(target, id)?;
            Ok(size)
        });
        assert!(
            matches!(result, Err(Error::ReleaseUnavailable)),
            "{result:?}"
        );
        let answer = home.save::<SeenSize>(&pin, parent(), |p, _| {
            p.produce::<SeenSize>(child, |c, _| Ok(c.get(doc)?.map_or(-1, |d| d.size)))
        });
        assert_eq!(answer.unwrap(), -1);
    }
}

#[test]
fn indirect_cycles_and_changing_keys_stop_before_stack_exhaustion() {
    fn next(c: &Confined<'_, Cad>, n: u64) -> Result<u64, Demanded<NoRefusal>> {
        c.produce::<PartCount>(Reading::for_rows(&n.to_le_bytes(), &[]), |child, _| {
            next(child, n + 1)
        })
    }
    let (home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let cycle = home.save::<PartCount>(&pin, parent(), |p, _| {
        p.produce::<PartCount>(Reading::for_rows(b"child", &[]), |c, _| {
            c.produce::<PartCount>(parent(), |_, _| Ok(1))
        })
    });
    assert!(matches!(cycle, Err(Error::CyclicProducerDependency)));
    let stop = pin
        .ask_once::<PartCount>(parent(), |p, _| next(p, 0))
        .unwrap_err();
    assert_eq!(
        stop.interruption(),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
    let translated = pin.demand::<PartAudit>(parent(), |p, _| {
        next(p, 0).map_err(|_| Demanded::Refused(TurnedDown::Because { code: 1 }))
    });
    assert!(matches!(
        translated,
        Err(Demanded::Stopped(ExecutionStop::BudgetExceeded))
    ));
    assert_eq!(home.memo_stats().unwrap().resident, 0);
}

#[test]
fn a_waiter_validates_the_shared_parent_on_its_own_commit() {
    let (_home, editor) = editor_home();
    let part = parts(&editor, 1)[0];
    let before = editor.pin().unwrap();
    change(&editor, part, 19);
    let after = editor.pin().unwrap();
    let (tx, rx) = mpsc::channel();
    let start = Barrier::new(2);
    let value = |c: &Confined<'_, Cad>, _: &Work| {
        c.produce::<PartCount>(Reading::for_rows(b"child", &[part.id()]), |r, _| {
            Ok(r.view(part)?.x as u64)
        })
    };
    thread::scope(|s| {
        s.spawn(|| {
            start.wait();
            tx.send(after.ask_once::<PartCount>(parent(), value))
                .unwrap();
        });
        let first = before.ask_once::<PartCount>(parent(), |c, work| {
            start.wait();
            assert!(matches!(
                rx.recv_timeout(Duration::from_millis(100)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ));
            value(c, work)
        });
        assert_eq!(first.unwrap(), 0);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap(),
            19
        );
    });
}

#[test]
fn a_child_cannot_read_from_a_captured_parent() {
    let (_home, editor) = editor_home();
    let part = parts(&editor, 1)[0];
    let result = editor.pin().unwrap().ask_once::<PartCount>(
        Reading::for_rows(b"outer", &[part.id()]),
        |p, _| {
            p.produce::<PartCount>(Reading::for_rows(b"inner", &[]), |_, _| {
                Ok(p.view(part)?.x as u64)
            })
        },
    );
    assert!(matches!(result, Err(Error::OutsideFootprint { .. })));
}

#[test]
fn a_released_typed_parent_shares_the_children_it_demanded() {
    for typed in [false, true] {
        let (home, editor) = editor_home();
        let part = parts(&editor, 1)[0];
        let pin = editor.pin().unwrap();
        let child = |c: &Confined<'_, Cad>, runs: &std::cell::Cell<u32>| {
            c.produce::<PartCount>(Reading::for_rows(b"leaf", &[part.id()]), |r, _| {
                runs.set(runs.get() + 1);
                Ok(r.view(part)?.x as u64)
            })
        };
        let runs = std::cell::Cell::new(0);
        for name in [b"first".as_slice(), b"second"] {
            let reading = Reading::for_rows(name, &[]);
            if typed {
                pin.demand::<PartAudit>(reading, |c, _| child(c, &runs).map_err(Demanded::widen))
                    .unwrap();
            } else {
                pin.ask_once::<PartCount>(reading, |c, _| child(c, &runs))
                    .unwrap();
            }
        }
        assert_eq!(home.memo_stats().unwrap().resident, 3);
        assert_eq!(runs.get(), 1, "typed {typed}");
    }
}

#[test]
fn the_configured_producer_depth_counts_the_root() {
    use std::num::NonZeroUsize;
    let budget = MemoBudget::default();
    assert!(budget
        .producer_depth(NonZeroUsize::new(17).unwrap())
        .is_none());
    let budget = budget.producer_depth(NonZeroUsize::MIN).unwrap();
    let home = open_on(RamMedia::new(&RamDisk::new()), config().memo_budget(budget));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let pin = editor.pin().unwrap();
    let child = Reading::for_rows(b"child", &[]);
    let error = pin
        .ask_once::<PartCount>(parent(), |p, _| {
            p.produce::<PartCount>(child, |_, _| panic!("child must not start"))
        })
        .unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
    assert_eq!(pin.ask_once::<PartCount>(child, |_, _| Ok(7)).unwrap(), 7);
}
