//! Publication callbacks place another session's commit on either side
//! of the rewind. The model uses only heads observed at commit time.
use super::program::{configured, Edit, Ledger, Vault, HOME};
use super::{run_matrix, world::setup};
use dst_court::{Matrix, Rng};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use worth_query_host::{
    Acted, BranchId, CommitId, CursorKey, Error, HistoryStep, Home, HomeConfig, ManualClock,
    RamDisk, RamMedia, Run, Session, Timestamp, MAIN,
};

fn edit(writer: &Session<Vault>, amount: i64) -> CommitId {
    writer
        .act::<Edit, _>(Run::Fresh, writer.principal(), None, |w| {
            w.insert(Ledger { amount })
        })
        .and_then(Acted::executed)
        .expect("edit")
        .1
        .commit()
        .expect("new head")
}

fn head(session: &Session<Vault>) -> CommitId {
    session.pin().expect("pin").commit()
}

fn at(line: BranchId, head: CommitId) -> HistoryStep {
    HistoryStep::At { line, head }
}

fn race(home: &Home<Vault>, session: &Session<Vault>, before: bool, amount: i64) {
    let parent = head(session);
    let original = edit(session, amount);
    let other = home.session(session.principal()).expect("racing writer");
    let (send, receive) = mpsc::channel();
    let once = AtomicBool::new(true);
    let interleave = move || {
        if once.swap(false, Ordering::SeqCst) {
            let seen = head(&other);
            send.send((seen, edit(&other, amount + 1)))
                .expect("report race");
        }
    };
    let history = session.history();
    let result = if before {
        // The first global publication registers the keeper.
        let _listener = home.home_work(interleave).expect("fork wake");
        history.undo()
    } else {
        // Only the rewind itself changes the watched branch.
        let stream = session.changes().expect("changes");
        stream.on_dirty(interleave).expect("undo wake");
        history.undo()
    };
    let (seen, raced) = receive.try_recv().expect("race fired");
    let (landing, future) = if before {
        assert_eq!(seen, original);
        (original, raced)
    } else {
        assert_eq!(seen, parent);
        (parent, original)
    };
    let lines = history.lines().expect("recorded futures");
    let kept = lines.last().expect("keeper");
    assert_eq!((kept.parent(), kept.forked_at()), (MAIN, landing));
    assert_eq!(head(session), if before { landing } else { raced });
    assert_eq!(result.expect("undo"), at(MAIN, landing));
    // End in-place redo. Only a correct keeper can now recover the edit.
    let current = edit(session, amount + 2);
    assert_eq!(
        history.checkout_history(kept.line()).expect("future"),
        at(kept.line(), future)
    );
    assert_eq!(
        history.checkout_history(MAIN).expect("main"),
        at(MAIN, current)
    );
}

#[test]
fn undo_keeps_the_exact_future_across_publication_and_truncation() {
    run_matrix(
        &Matrix::new("undo_publication", 8, 8),
        |seed, steps, trace| {
            let mut rng = Rng::new(seed);
            let limit = 1 + rng.index(3);
            let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
            let config = HomeConfig::new(HOME, clock, CursorKey::new([9; 32])).recent_steps(limit);
            let (home, _) = configured(RamMedia::new(&RamDisk::new()), config)
                .open()
                .expect("open");
            let ids = setup(&home);
            let editor = home.session(ids.editor).expect("editor");
            let peer = home.session(ids.editor).expect("peer");
            let reader = home.session(ids.alice).expect("read only");
            let history = editor.history();
            let first = rng.chance(1, 2);
            for step in 0..steps {
                let before = if step < 2 {
                    first == (step == 0)
                } else {
                    rng.chance(1, 2)
                };
                trace.op(
                    step,
                    if before {
                        "commit at fork"
                    } else {
                        "commit at undo"
                    },
                );
                let writer = if rng.chance(1, 2) { &editor } else { &peer };
                race(&home, writer, before, step as i64 * 10);
                let lines = history.lines().expect("lines");
                assert_eq!(lines.len(), (step + 1).min(limit));
                if step == 0 {
                    let origin = lines[0].line();
                    history.checkout_history(origin).expect("origin");
                    history.bookmark("saved").expect("pin");
                    history.checkout_history(MAIN).expect("main");
                }
                if step >= limit {
                    let marks = history.bookmarks().expect("marks");
                    let mark = &marks[0];
                    assert_eq!(
                        history.checkout_history(mark.origin()).expect("retired"),
                        HistoryStep::TruncatedBoundary
                    );
                    let previous = head(&editor);
                    let future = edit(&peer, 100 + step as i64);
                    assert_eq!(history.undo().expect("rewind"), at(MAIN, previous));
                    let snapshot = history.lines().expect("before viewer");
                    let choices = history.redo_choices().expect("choices");
                    assert!(choices.contains(&MAIN));
                    assert!(matches!(
                        reader.history().goto_bookmark("saved"),
                        Err(Error::Authz(_))
                    ));
                    assert!(matches!(
                        reader.history().remove_bookmark("saved"),
                        Err(Error::Authz(_))
                    ));
                    assert_eq!(reader.branch().expect("unmoved"), MAIN);
                    assert_eq!(head(&reader), previous);
                    assert_eq!(history.bookmarks().expect("unchanged"), marks);
                    assert_eq!(history.lines().expect("no new lines"), snapshot);
                    assert_eq!(history.redo_choices().expect("same tip"), choices);
                    let redone = if rng.chance(1, 2) {
                        history.redo()
                    } else {
                        peer.history().redo_to(MAIN)
                    };
                    assert_eq!(redone.expect("redo"), at(MAIN, future));
                    let returned = history.goto_bookmark("saved").expect("return via pin");
                    assert_eq!(
                        returned,
                        at(editor.branch().expect("new line"), mark.commit())
                    );
                    assert_eq!(head(&peer), future);
                    history.checkout_history(MAIN).expect("return");
                }
            }
            history.remove_bookmark("saved").expect("remove via pin");
            assert!(history.bookmarks().expect("empty").is_empty());
        },
    );
}
