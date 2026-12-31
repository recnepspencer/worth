//! A read grant that lapses between an attempt's opening and its seal never
//! lets that attempt publish what it decided under the grant. Whatever the
//! writer consulted — the branch right and table behind a query, or the
//! visibility of an edge's endpoint — the attempt runs again under the
//! authority that stands at its seal, even though the write itself needs
//! only a right that never lapsed. A row the writer may not see answers
//! exactly as one that does not exist, so it reruns exactly as often.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use worth_query_ops::OpsCommittedExt;

use worth_query_decl::{EntityRef, Rights, Timestamp};
use worth_query_host::{Acted, Grant, GrantTarget, Home, Run, Session};
use worth_query_open::{ManualClock, RamDisk, RamMedia};

use super::fixture::{
    clock, config_at, open_on_with_hooks, principal, text, Cad, CadHooks, CadOp, CadOps,
    DeletePart, EditCad, LapseAttach, LapseReadRow, Part, QueryPartsAtX, EDITED_ELSEWHERE, EDITOR,
    VIEWER,
};

/// The instant the reader's grant on the other scope lapses.
const LAPSES: i64 = 5_000_000;

/// A home with a part at `x = 1` in the shared scope and one, `nut`, in
/// another scope, and a reader who may write the shared scope and may read
/// that other one only until [`LAPSES`]. `hidden` sits in a third scope the
/// reader may never see; `absent` was deleted before the reader begins.
struct Lapsing {
    hooks: CadHooks,
    _clock: Arc<ManualClock>,
    _home: Home<Cad>,
    reader: Session<Cad>,
    nut: EntityRef<Part>,
    hidden: EntityRef<Part>,
    absent: EntityRef<Part>,
}

fn lapsing_reader() -> Lapsing {
    let clock = clock();
    let hooks = CadHooks::default();
    *hooks.lapse_clock.lock().unwrap() = Some(clock.clone());
    let home = open_on_with_hooks(
        RamMedia::new(&RamDisk::new()),
        config_at(clock.clone()),
        hooks.clone(),
    );
    let (author, reader) = (
        principal(&home, "author", EDITOR),
        principal(&home, "reader", EDITOR),
    );
    let [lapsing, unseen] = EDITED_ELSEWHERE.map(GrantTarget::Scope);
    let grants = [
        Grant::allow(
            worth_query_host::grant_named(b"author"),
            author,
            Rights::of(EDITOR),
            lapsing,
        ),
        Grant::allow(
            worth_query_host::grant_named(b"author unseen"),
            author,
            Rights::of(EDITOR),
            unseen,
        ),
        Grant::allow(
            worth_query_host::grant_named(b"reader"),
            reader,
            Rights::of(VIEWER),
            lapsing,
        )
        .expiring_at(Timestamp::from_unix_micros(LAPSES)),
    ];
    for grant in &grants {
        home.govern(|tx| tx.grant(grant)).unwrap();
    }
    let author = home.session(author).unwrap();
    let (res, _) = author
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::InsertPart {
                        scope: None,
                        name: text("bolt"),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: Some(EDITED_ELSEWHERE[0].get()),
                        name: text("nut"),
                        x: 1,
                        y: 2,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: Some(EDITED_ELSEWHERE[1].get()),
                        name: text("hidden"),
                        x: 2,
                        y: 0,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: None,
                        name: text("absent"),
                        x: 3,
                        y: 0,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (nut, hidden, absent) = (res.parts[1], res.parts[2], res.parts[3]);
    author
        .act(Run::fresh(DeletePart { part: absent }))
        .and_then(Acted::executed)
        .unwrap();
    Lapsing {
        hooks,
        _clock: clock,
        reader: home.session(reader).unwrap(),
        _home: home,
        nut,
        hidden,
        absent,
    }
}

#[test]
fn a_query_answered_under_a_lapsing_grant_reruns_at_seal_under_the_lapsed_one() {
    let Lapsing { hooks, reader, .. } = lapsing_reader();
    let (_, committed) = reader
        .act(Run::fresh(QueryPartsAtX {
            x: 1,
            pause_first: true,
            mark: true,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let found = hooks.query_counts.lock().unwrap().clone();
    assert_eq!(
        (found, committed.attempts()),
        (vec![2, 1], 2),
        "the attempt that saw the lapsed row published"
    );
}

#[test]
fn an_edge_to_a_row_seen_under_a_lapsing_grant_is_refused_at_seal() {
    let Lapsing {
        hooks, reader, nut, ..
    } = lapsing_reader();
    let refused = reader
        .act(Run::fresh(LapseAttach { target: nut }))
        .and_then(Acted::executed);
    assert!(
        matches!(refused, Err(ref __e) if __e.not_found() == Some(nut.id())),
        "{refused:?}"
    );
    assert_eq!(
        hooks.lapse_attempts.load(Ordering::SeqCst),
        2,
        "the lapse reran the attempt"
    );
}

/// What reading `target` answers, and how many attempts the action took,
/// when an unrelated read grant lapses before it seals.
fn read_while_lapsing(target: fn(&Lapsing) -> EntityRef<Part>) -> (bool, u32) {
    let world = lapsing_reader();
    let target = target(&world);
    let (seen, _) = world
        .reader
        .act(Run::fresh(LapseReadRow { target }))
        .and_then(Acted::executed)
        .unwrap();
    (
        seen,
        world.hooks.lapse_attempts.load(Ordering::SeqCst) as u32,
    )
}

#[test]
fn an_absent_row_and_a_hidden_one_read_alike_while_a_grant_lapses() {
    let absent = read_while_lapsing(|world| world.absent);
    assert_eq!(absent, (false, 2), "the lapse reran the attempt");
    assert_eq!(read_while_lapsing(|world| world.hidden), absent);
}
