//! Live change streams classify each changed row for their principal, and
//! disclosure fingerprints separate audiences exactly when their views
//! differ. A poll refused at any step after a change arrived leaves the
//! change to the next poll, which tells it once.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_host::{
    Acted, ChangeKind, Frame, Home, Pace, RamDisk, RamMedia, RowChange, Run, Session, MAIN,
};

use super::fixture::{
    editor_home, entrant, part, principal, Cad, Edit, Held, Part, PartsAtX, RefusedReads, Seen,
    VIEWER,
};

#[test]
fn change_stream_reports_inserts_updates_and_removals() {
    let (_home, editor) = editor_home();
    let mut stream = editor.changes().unwrap();
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = woken.clone();
    stream
        .on_dirty(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    let (a, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("a", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(woken.load(Ordering::SeqCst) >= 1);
    let Frame::Delta(inserted) = stream.poll().unwrap() else {
        panic!("no delta")
    };
    assert_eq!(inserted.len(), 1);
    assert_eq!(
        (
            inserted[0].entity,
            inserted[0].row,
            inserted[0].kind.clone()
        ),
        (a.id(), "cad.part", ChangeKind::Inserted)
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.add(a, Part::REVISIONS, 1)
        })
        .and_then(Acted::executed)
        .unwrap();
    let Frame::Delta(updated) = stream.poll().unwrap() else {
        panic!("no delta")
    };
    assert_eq!(
        updated[0].kind,
        ChangeKind::Updated {
            fields: vec![Part::REVISIONS.id()]
        }
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(a))
        .and_then(Acted::executed)
        .unwrap();
    let Frame::Delta(removed) = stream.poll().unwrap() else {
        panic!("no delta")
    };
    assert_eq!(removed[0].kind, ChangeKind::Removed);
    assert_eq!(stream.poll().unwrap(), Frame::Quiet);
}

#[test]
fn change_stream_of_an_ungranted_principal_sees_no_rows() {
    let (home, editor) = editor_home();
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    let mut stream = stranger.changes().unwrap();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("a", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(stream.poll().unwrap(), Frame::Quiet);
}

#[test]
fn disclosure_fingerprint_is_stable_for_one_view_and_moves_with_its_grants() {
    let (home, editor) = editor_home();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("a", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let pinned = viewer.pin().unwrap();
    let before = pinned.disclosure_fingerprint().unwrap();
    assert_eq!(
        before,
        viewer.pin().unwrap().disclosure_fingerprint().unwrap()
    );
    assert_ne!(
        before,
        editor.pin().unwrap().disclosure_fingerprint().unwrap()
    );
    home.govern(|tx| {
        tx.revoke(
            worth_query_host::GrantTarget::Scope(super::fixture::SCOPE),
            worth_query_host::grant_named(b"viewer"),
        )
    })
    .unwrap();
    assert_ne!(
        before,
        viewer.pin().unwrap().disclosure_fingerprint().unwrap()
    );
    assert_ne!(
        before,
        pinned.disclosure_fingerprint().unwrap(),
        "a revocation reaches a snapshot pinned before it"
    );
}

#[test]
fn a_stream_whose_changes_overflow_its_byte_window_reports_lag() {
    let home = super::fixture::open_on(
        worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new()),
        super::fixture::config().delivery(worth_query_host::DeliveryPolicy {
            change_window_bytes: 1,
            ..Default::default()
        }),
    );
    let editor = home
        .session(principal(&home, "editor", super::fixture::EDITOR))
        .unwrap();
    let mut stream = editor.changes().unwrap();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bolt", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(
        stream.poll().unwrap() == Frame::Reset(1),
        "one row already overflows a one-byte window"
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("nut", 2, 2))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(matches!(stream.poll().unwrap(), Frame::Reset(_)));
}

#[test]
fn a_stream_resuming_from_lag_wakes_on_the_very_next_commit() {
    let home = super::fixture::open_on(
        worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new()),
        super::fixture::config().delivery(worth_query_host::DeliveryPolicy {
            live_capacity: std::num::NonZeroUsize::MIN,
            ..Default::default()
        }),
    );
    let editor = home
        .session(principal(&home, "editor", super::fixture::EDITOR))
        .unwrap();
    let mut page = Held::new(editor.live(PartsAtX { x: 1 }, Pace::immediate()).unwrap());
    page.on_dirty(|| {}).unwrap();
    assert_eq!(page.poll(), Seen::Rows(0));
    let mut stream = editor.changes().unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    stream
        .on_dirty(move || {
            count.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    let insert = |name: &str| {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.insert(part(name, 1, 1))
            })
            .and_then(Acted::executed)
            .unwrap()
            .0
    };
    let next = insert("bolt");
    insert("nut");
    assert_eq!(wakes.swap(0, Ordering::SeqCst), 1);
    assert_eq!(stream.poll().unwrap(), Frame::Reset(1));
    assert_eq!(page.poll(), Seen::Rows(2));
    assert_eq!(
        (page.stats().wakes_delivered, page.stats().evaluations),
        (1, 2)
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(next, Part::Y, 9)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert_eq!(page.stats().wakes_delivered, 2);
    assert_eq!(page.poll(), Seen::Rows(2));
    assert_eq!(page.stats().evaluations, 3);
    assert_eq!(page.rows()[1].entity(), next.id());
    assert!(matches!(stream.poll().unwrap(), Frame::Delta(rows)
        if rows.len() == 1 && rows[0].entity == next.id()));
    assert_eq!(stream.poll().unwrap(), Frame::Quiet);
}

#[test]
fn the_change_window_counts_the_field_ids_of_an_update() {
    use std::mem::size_of;
    use worth_query_decl::FieldId;
    use worth_query_host::{RamDisk, RamMedia, RowChange};
    let poll = |bytes: usize, two: bool| {
        let config = super::fixture::config().delivery(worth_query_host::DeliveryPolicy {
            change_window_bytes: u64::try_from(bytes).unwrap(),
            ..Default::default()
        });
        let home = super::fixture::open_on(RamMedia::new(&RamDisk::new()), config);
        let editor = home
            .session(principal(&home, "editor", super::fixture::EDITOR))
            .unwrap();
        let (row, _) = editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.insert(part("a", 1, 1))
            })
            .and_then(Acted::executed)
            .unwrap();
        let mut stream = editor.changes().unwrap();
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                if two {
                    w.set(row, Part::Y, 3)?;
                }
                w.set(row, Part::X, 2)
            })
            .and_then(Acted::executed)
            .unwrap();
        stream.poll().unwrap()
    };
    for fields in [vec![Part::X.id()], vec![Part::X.id(), Part::Y.id()]] {
        let bytes = size_of::<RowChange>() + fields.len() * size_of::<FieldId>();
        let two = fields.len() == 2;
        assert_eq!(poll(bytes - 1, two), Frame::Reset(1));
        let Frame::Delta(changes) = poll(bytes, two) else {
            panic!("the update fits exactly")
        };
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, ChangeKind::Updated { fields });
    }
}

/// One way a stream comes to owe its reader something.
struct Owing {
    named: &'static str,
    /// Unread commits the stream retains.
    capacity: usize,
    window: u64,
    commits: usize,
    /// The steps of its poll that can fail once the subscription is drained.
    after_drain: usize,
    told: fn(&StreamFrame) -> bool,
}

type StreamFrame = Frame<u64, Vec<RowChange>>;

fn editor_under(
    clock: &Arc<RefusedReads>,
    bytes: u64,
    capacity: usize,
) -> (Home<Cad>, Session<Cad>) {
    let config =
        super::fixture::config_at(clock.clone()).delivery(worth_query_host::DeliveryPolicy {
            change_window_bytes: bytes,
            live_capacity: capacity.try_into().unwrap(),
            ..Default::default()
        });
    let home = super::fixture::open_on(RamMedia::new(&RamDisk::new()), config);
    let editor = home
        .session(principal(&home, "editor", super::fixture::EDITOR))
        .unwrap();
    (home, editor)
}

fn insert(session: &Session<Cad>, name: &str) {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part(name, 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
}

/// How the first poll owing `owing`'s commits ended with its `nth` wall
/// reading refused (`None` when it read less often), then the frame that
/// told them, the poll after it, and the one after a later commit.
fn told_past(owing: &Owing, nth: u64) -> (Option<Result<(), ()>>, [StreamFrame; 3]) {
    let clock = RefusedReads::new();
    let (_home, editor) = editor_under(&clock, owing.window, owing.capacity);
    let mut stream = editor.changes().unwrap();
    for i in 0..owing.commits {
        insert(&editor, &format!("owed{i}"));
    }
    let (first, reached) = clock.refusing(nth, || stream.poll());
    let ended = reached.then(|| first.as_ref().map(drop).map_err(drop));
    let told = first.unwrap_or_else(|_| stream.poll().unwrap());
    let after = stream.poll().unwrap();
    insert(&editor, "later");
    (ended, [told, after, stream.poll().unwrap()])
}

#[test]
fn a_change_survives_a_poll_refused_at_any_step_and_is_told_once() {
    let wide = 1 << 20;
    let cases = [
        Owing {
            named: "commits owe a delta",
            capacity: 8,
            window: wide,
            commits: 2,
            after_drain: 2,
            told: |frame| matches!(frame, Frame::Delta(rows) if rows.len() == 2),
        },
        Owing {
            named: "a lag owes a reset",
            capacity: 1,
            window: wide,
            commits: 3,
            after_drain: 1,
            told: |frame| *frame == Frame::Reset(2),
        },
        Owing {
            named: "commits past the byte window owe a reset",
            capacity: 8,
            window: 1,
            commits: 2,
            after_drain: 3,
            told: |frame| *frame == Frame::Reset(2),
        },
    ];
    for owing in &cases {
        let runs: Vec<_> = (1..).map(|nth| told_past(owing, nth)).take(16).collect();
        let steps = runs.iter().take_while(|(ended, _)| ended.is_some()).count();
        let clean = &runs[steps].1;
        assert!((owing.told)(&clean[0]), "{}: {:?}", owing.named, clean[0]);
        assert_eq!(clean[1], Frame::Quiet, "{}", owing.named);
        for (step, (ended, told)) in runs[..steps].iter().enumerate() {
            if *ended == Some(Err(())) {
                assert_eq!(told, clean, "{}, refused at step {step}", owing.named);
            }
        }
        // The subscription samples the clock as it is drained. Refused there
        // it owes a lag of its own, so the poll answers instead of failing.
        let drained = runs.iter().position(|(ended, _)| *ended == Some(Ok(())));
        let drained = drained.expect("the drain samples the clock");
        assert_eq!(steps - drained - 1, owing.after_drain, "{}", owing.named);
        assert_eq!(runs[drained].1[1], Frame::Quiet, "{}", owing.named);
    }
}

/// The wall readings of a poll on the branch its stream already follows:
/// entering the branch, the drain, and the first read after it.
const ENTERING: u64 = 1;
const READING: u64 = 3;
/// Those a switch of branch takes before them.
const FOLLOWING: u64 = 3;

#[test]
fn a_stream_repays_what_refused_polls_drained_as_the_delivery_model_proves() {
    use super::lean_vectors::{definition, numbers};
    let model = include_str!("../../../../proofs/lean/live_footprint/LiveFootprint.lean");
    let list = |name: &str| numbers(definition(model, name));
    let retained = usize::try_from(list("retained")[0]).unwrap();
    let clock = RefusedReads::new();
    let (home, editor) = editor_under(&clock, 1 << 20, retained);
    // Two branches one authority decides, each with a row the other lacks.
    let feature = editor.branches().create("feature").unwrap();
    let elsewhere = home.session(editor.principal()).unwrap();
    elsewhere.branches().switch(feature).unwrap();
    insert(&elsewhere, "feature only");
    insert(&editor, "main only");
    let mut stream = editor.changes().unwrap();
    let (mut landed, mut told) = (0, Vec::new());
    for step in list("streamScript").chunks(3) {
        for _ in 0..step[0] {
            landed += 1;
            insert(&editor, &format!("landed{landed}"));
        }
        if step[1] == 1 {
            let on = editor.branch().unwrap();
            let other = if on == MAIN { feature } else { MAIN };
            editor.branches().switch(other).unwrap();
        }
        let frame = match step[2] {
            0 => stream.poll(),
            at => {
                let nth = if at == 1 { ENTERING } else { READING } + step[1] * FOLLOWING;
                let (refused, reached) = clock.refusing(nth, || stream.poll());
                assert!(reached && refused.is_err(), "{step:?}: {refused:?}");
                refused
            }
        };
        match frame {
            Ok(Frame::Quiet) => told.push(0),
            Ok(Frame::Delta(_)) => told.push(1),
            Ok(Frame::Reset(missed)) => told.extend([2, missed]),
            Err(_) => told.push(3),
            Ok(Frame::Pending { .. }) => panic!("a change stream has no pace"),
        }
    }
    assert_eq!(told, list("streamVector"));
}
