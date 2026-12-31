//! A parent reads no part itself. Only the answer it was given can move
//! it, even after that answer or the entire resident store is gone.
use super::{parts, Cad, Part, PartCount};
use crate::suite::fixture::{
    answered, audit_parts, config, count_parts, counting_home, editor_home, open_on, principal,
    screened, seen_size, Count, Drive, Interlude, PartAudit, RelayedSize, SeenSize, TurnedDown,
    EDITOR,
};
use crate::suite::one_job::{runs, taken, AskOnce, SaveOnce};
use crate::suite::posture_isolation::{drive_in, refile};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use worth_query_decl::{Ability, EntityRef, Rights};
use worth_query_host::{
    Acted, Demanded, Grant, GrantTarget, Home, PinnedSnapshot, Run, Session, SnapshotRead,
};
use worth_query_open::{MemoBudget, RamDisk, RamMedia};

fn change(editor: &Session<Cad>, part: EntityRef<Part>, x: i64) {
    editor
        .act(Run::fresh(crate::suite::fixture::EditCad {
            batch: crate::suite::fixture::CadOps {
                ops: vec![crate::suite::fixture::CadOp::SetPartX { part, x }],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
}

/// A cad home whose chains of questions are held once they reach the part.
fn held_at_the_leaf() -> (Home<Cad>, Session<Cad>, Interlude) {
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let media = RamMedia::new(&RamDisk::new());
    let home = counting_home(media, config(), move |c, asked| {
        if matches!(asked.count, Count::Below(_, 0)) {
            hold.pause();
        }
        count_parts(c, asked)
    });
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, editor, interlude)
}

fn unanswered<T: std::fmt::Debug>(early: Result<T, mpsc::RecvTimeoutError>) {
    assert!(
        matches!(early, Err(mpsc::RecvTimeoutError::Timeout)),
        "{early:?}"
    );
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
        let ask = |depth| {
            let pin = editor.pin().unwrap();
            runs::<Cad, PartCount, _>(&home, &pin, || {
                pin.once::<PartCount>(Count::Below(part, depth)).unwrap()
            })
        };
        if warm {
            assert_eq!(ask(1), (0, 2));
        }
        assert_eq!(ask(2), (0, if warm { 1 } else { 3 }));
        assert!(
            worth_query_ops::OpsHome::new(&home)
                .memo_stats()
                .unwrap()
                .resident
                <= capacity
        );
        if capacity == 4 {
            assert_eq!(ask(2), (0, 0));
        }
        change(&editor, part, 42);
        assert_eq!(ask(2), (42, 3), "warm {warm}, room for {capacity}");
    }
}

#[test]
fn an_answer_around_a_child_that_failed_is_handed_over_and_never_kept() {
    let media = RamMedia::new(&RamDisk::new());
    let home = counting_home(media, config(), |c, asked| match &asked.count {
        Count::X(id) if c.view(*id)?.x == 0 => {
            Err(worth_query_host::Error::not_found_entity(id.id()).into())
        }
        Count::X(_) => Ok(22),
        Count::Exists(id) => match c.ask::<PartCount>(&Count::X(*id).into()) {
            Err(Demanded::Host(ref e)) if e.not_found().is_some() => Ok(11),
            other => Ok(answered(other?)),
        },
        Count::Page
        | Count::All
        | Count::First
        | Count::AtX(_)
        | Count::Costly
        | Count::Cost(_)
        | Count::SumX(_)
        | Count::Slots(..)
        | Count::Constant(_)
        | Count::Sum(_)
        | Count::Below(..) => count_parts(c, asked),
    });
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let part = parts(&editor, 1)[0];
    let ask = || {
        let pin = editor.pin().unwrap();
        let save = || home.save::<PartCount>(&pin, Count::Exists(part)).unwrap();
        runs::<Cad, PartCount, _>(&home, &pin, save)
    };
    let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
    assert_eq!(ask(), (11, 2));
    assert_eq!(
        ask(),
        (11, 2),
        "nothing tells when the child answers after all"
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).media_counters().writes,
        writes
    );
    change(&editor, part, 1);
    assert_eq!(ask(), (22, 2));
    assert_eq!(ask(), (22, 0));
}

#[test]
fn durable_children_and_their_parents_survive_reopen_and_track_edits() {
    let disk = RamDisk::new();
    let open = || open_on(RamMedia::new(&disk), config());
    let home = open();
    let actor = principal(&home, "editor", EDITOR);
    let part = parts(&home.session(actor).unwrap(), 1)[0];
    // Two parents of one child.
    let (first, second) = (Count::Below(part, 1), Count::Below(part, 0));
    let audited = |home: &Home<Cad>, pin: &PinnedSnapshot<Cad>| {
        runs::<Cad, PartCount, _>(home, pin, || {
            taken(
                home.persist::<PartAudit>(pin, &second.clone().into())
                    .unwrap(),
            )
        })
    };
    let counted = |home: &Home<Cad>, pin: &PinnedSnapshot<Cad>| {
        runs::<Cad, PartCount, _>(home, pin, || {
            home.save::<PartCount>(pin, first.clone()).unwrap()
        })
    };
    let pin = home.session(actor).unwrap().pin().unwrap();
    assert_eq!(counted(&home, &pin), (0, 2));
    drop(pin);
    home.close().unwrap();
    drop(home);
    let home = open();
    let pin = home.session(actor).unwrap().pin().unwrap();
    assert_eq!(audited(&home, &pin), (0, 0), "the child was saved");
    drop(pin);
    home.close().unwrap();
    drop(home);
    let home = open();
    let editor = home.session(actor).unwrap();
    let pin = editor.pin().unwrap();
    let audits = runs::<Cad, PartAudit, _>(&home, &pin, || audited(&home, &pin));
    assert_eq!(audits, ((0, 0), 0), "and so was its second parent");
    assert_eq!(counted(&home, &pin), (0, 0));
    change(&editor, part, 8);
    let pin = editor.pin().unwrap();
    assert_eq!(counted(&home, &pin), (8, 2));
    assert_eq!(audited(&home, &pin), (8, 0));
}

#[test]
fn a_parent_waits_for_the_child_another_request_is_computing() {
    let (home, editor, interlude) = held_at_the_leaf();
    let part = parts(&editor, 1)[0];
    let pin = editor.pin().unwrap();
    let ask = |depth| pin.once::<PartCount>(Count::Below(part, depth));
    let (tx, rx) = mpsc::channel();
    thread::scope(|s| {
        let child = interlude.during(
            || ask(0),
            || {
                s.spawn(|| tx.send(ask(2)));
                unanswered(rx.recv_timeout(Duration::from_millis(100)));
            },
        );
        assert_eq!(child.unwrap(), 0);
        let parent = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(parent.unwrap(), 0);
    });
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .hits,
        1
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .misses,
        3
    );
    change(&editor, part, 7);
    let answer = editor.pin().unwrap();
    let answer = answer.once::<PartCount>(Count::Below(part, 2));
    assert_eq!(answer.unwrap(), 7);
}

#[test]
fn a_temporary_grant_must_survive_the_parent_handoff_even_on_a_child_hit() {
    for warm in [false, true] {
        let interlude = Interlude::default();
        let hold = interlude.clone();
        let home =
            worth_query_open::HomeBuilder::<Drive>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_recipe::<SeenSize>(seen_size)
                .bind_recipe::<RelayedSize>(move |c, doc| {
                    let size = answered(c.ask::<SeenSize>(doc)?);
                    hold.pause();
                    Ok(size)
                });
        let (home, editor, reader, (first, second, doc)) = drive_in(home.open().unwrap().0);
        refile(&editor, doc, (first, second));
        let hidden = reader.pin().unwrap();
        assert!(!hidden.exists(doc).unwrap());
        let id = worth_query_host::grant_named(b"short");
        let target = GrantTarget::Entity(second.id());
        let read = Rights::of(&[Ability::Read]);
        let grant = Grant::allow(id, reader.principal(), read, target);
        home.govern(|tx| tx.grant(&grant)).unwrap();
        let shown = reader.pin().unwrap();
        if warm {
            assert_eq!(home.save::<SeenSize>(&shown, doc).unwrap(), 7);
        }
        let relay = || home.save::<RelayedSize>(&shown, doc);
        let result = interlude.during(relay, || {
            home.govern(|tx| tx.revoke(target, id)).unwrap();
        });
        assert!(
            matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
            "{result:?}"
        );
        assert_eq!(home.save::<RelayedSize>(&hidden, doc).unwrap(), -1);
    }
}

#[test]
fn a_grant_that_starts_while_a_parent_runs_reaches_no_answer_of_that_request() {
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let home =
        worth_query_open::HomeBuilder::<Drive>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_recipe::<SeenSize>(seen_size)
            .bind_recipe::<RelayedSize>(move |c, doc| {
                hold.pause();
                Ok(answered(c.ask::<SeenSize>(doc)?))
            });
    let (home, editor, reader, (first, second, doc)) = drive_in(home.open().unwrap().0);
    refile(&editor, doc, (first, second));
    let pin = reader.pin().unwrap();
    let id = worth_query_host::grant_named(b"short");
    let target = GrantTarget::Entity(second.id());
    let relay = || home.save::<RelayedSize>(&pin, doc);
    let result = interlude.during(relay, || {
        let read = Rights::of(&[Ability::Read]);
        let grant = Grant::allow(id, reader.principal(), read, target);
        home.govern(|tx| tx.grant(&grant)).unwrap();
        // Another request answers the child under the grant meanwhile.
        let warmed = home.save::<SeenSize>(&reader.pin().unwrap(), doc);
        assert_eq!(warmed.unwrap(), 7);
    });
    assert!(
        matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{result:?}"
    );
    home.govern(|tx| tx.revoke(target, id)).unwrap();
    assert_eq!(home.save::<RelayedSize>(&pin, doc).unwrap(), -1);
}

#[test]
fn cycles_and_ever_new_questions_stop_before_stack_exhaustion() {
    let media = RamMedia::new(&RamDisk::new());
    let home = worth_query_open::HomeBuilder::<Cad>::new(media, config())
        .provide(crate::suite::fixture::CadHooks::default())
        .bind_recipe::<PartCount>(|c, asked| match asked.count {
            Count::Constant(n) => Ok(answered(
                c.ask::<PartCount>(&Count::Constant(1 - n).into())?,
            )),
            Count::Slots(n, to) => Ok(answered(
                c.ask::<PartCount>(&Count::Slots(n + 1, to).into())?,
            )),
            Count::Page
            | Count::All
            | Count::First
            | Count::AtX(_)
            | Count::Costly
            | Count::X(_)
            | Count::Cost(_)
            | Count::Exists(_)
            | Count::SumX(_)
            | Count::Sum(_)
            | Count::Below(..) => count_parts(c, asked),
        })
        .bind_recipe::<PartAudit>(|c, asked| {
            audit_parts(c, asked).map_err(|_| Demanded::Refused(TurnedDown::Because { code: 1 }))
        });
    let home = screened(home).open().unwrap().0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let pin = editor.pin().unwrap();
    let cycle = home.save::<PartCount>(&pin, Count::Constant(0));
    assert!(
        matches!(cycle, Err(ref e) if e.code() == "HOST_MEMO_CYCLE"),
        "{cycle:?}"
    );
    let endless = Count::Slots(0, 0);
    let stop = pin.once::<PartCount>(endless.clone()).unwrap_err();
    assert_eq!(
        stop.interruption(),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
    let translated = pin.demand::<PartAudit>(&endless.into()).unwrap_err();
    assert_eq!(
        translated.interruption(),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
}

#[test]
fn a_waiter_validates_the_shared_parent_on_its_own_commit() {
    let (_home, editor, interlude) = held_at_the_leaf();
    let part = parts(&editor, 1)[0];
    let before = editor.pin().unwrap();
    change(&editor, part, 19);
    let after = editor.pin().unwrap();
    let ask = |pin: &PinnedSnapshot<Cad>| pin.once::<PartCount>(Count::Below(part, 1));
    let (tx, rx) = mpsc::channel();
    thread::scope(|s| {
        let first = interlude.during(
            || ask(&before),
            || {
                s.spawn(|| tx.send(ask(&after)));
                unanswered(rx.recv_timeout(Duration::from_millis(100)));
            },
        );
        assert_eq!(first.unwrap(), 0);
        let second = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(second.unwrap(), 19);
    });
}

#[test]
fn a_released_parent_shares_the_children_it_asked_for() {
    for typed in [false, true] {
        let (home, editor) = editor_home();
        let part = parts(&editor, 1)[0];
        let pin = editor.pin().unwrap();
        let leaf = Count::X(part).tagged(0);
        let parents = || {
            for tag in 1..3 {
                let parent = Count::sum(std::slice::from_ref(&leaf)).tagged(tag);
                if typed {
                    taken(pin.demand::<PartAudit>(&parent).unwrap());
                } else {
                    pin.once::<PartCount>(parent).unwrap();
                }
            }
        };
        let ((), ran) = runs::<Cad, PartCount, _>(&home, &pin, parents);
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .memo_stats()
                .unwrap()
                .resident,
            3
        );
        let own = if typed { 0 } else { 2 };
        assert_eq!(ran, own + 1, "typed {typed}: the leaf ran once");
    }
}
