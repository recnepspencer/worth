//! Clock and publication callbacks place another session's move on either
//! side of the rewind, or inside its decision. The model uses only heads observed at commit time.
use super::super::dock_interleavings::Interleave;
use super::program::{configured, InsertLedger, Vault, HOME};
use super::{run_matrix, world::setup};
use dst_court::{Matrix, Rng};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use worth_query_decl::Timestamp;
use worth_query_host::{BranchId, CommitId, HistoryStep, Home, Session, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::OpsSessionExt;

fn home_keeping(lines: usize) -> (Home<Vault>, Arc<Interleave>) {
    let clock = Interleave::starting(Timestamp::from_unix_micros(1_000_000));
    let key = CursorKey::new([9; 32]);
    let config = HomeConfig::new(HOME, clock.clone(), key)
        .birth_key(crate::suite::birth_key())
        .delivery(worth_query_open::DeliveryPolicy {
            recent_steps: lines,
            ..Default::default()
        });
    let opened = configured(RamMedia::new(&RamDisk::new()), config).open();
    (opened.expect("open").0, clock)
}

fn edit(writer: &Session<Vault>, amount: i64) -> CommitId {
    writer
        .observe_publication(|s| s.act(InsertLedger { amount }))
        .expect("edit")
        .1
        .expect("new publication")
        .commit()
        .expect("new head")
}

fn head(session: &Session<Vault>) -> CommitId {
    session.pin().expect("pin").commit()
}

fn position(step: HistoryStep) -> (BranchId, CommitId) {
    match step {
        HistoryStep::Moved {
            line,
            head,
            selected: true,
        }
        | HistoryStep::Selected { line, head } => (line, head.head()),
        other => panic!("did not arrive: {other:?}"),
    }
}

fn race(
    (home, clock): (&Home<Vault>, &Interleave),
    session: &Session<Vault>,
    before: bool,
    amount: i64,
) {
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
    let history = &session;
    let observed = session.branch_head().expect("observe history head");
    let result = if before {
        // The front door reads the clock before the undo holds the branch.
        clock.arm(0, interleave);
        history.history().undo(&observed)
    } else {
        // Only the rewind itself changes the watched branch.
        let stream = session.changes().expect("changes");
        stream.on_dirty(interleave).expect("undo wake");
        history.history().undo(&observed)
    };
    let (seen, raced) = receive.try_recv().expect("race fired");
    let result = if before {
        assert!(matches!(result, Err(ref e) if e.code() == "REL_HEAD_MOVED"));
        assert_eq!(head(session), raced);
        history
            .history()
            .undo(&session.branch_head().expect("observe history head"))
    } else {
        result
    };
    let (landing, future) = if before {
        assert_eq!(seen, original);
        (original, raced)
    } else {
        assert_eq!(seen, parent);
        (parent, original)
    };
    let lines = history.history().lines().expect("recorded futures");
    let kept = lines.last().expect("keeper");
    assert_eq!((kept.parent(), kept.forked_at()), (MAIN, landing));
    assert_eq!(head(session), if before { landing } else { raced });
    assert_eq!(position(result.expect("undo")), (MAIN, landing));
    // End in-place redo. Only a correct keeper can now recover the edit.
    let current = edit(session, amount + 2);
    assert_eq!(
        position(history.history().checkout(kept.line()).expect("future")),
        (kept.line(), future)
    );
    assert_eq!(
        position(history.history().checkout(MAIN).expect("main")),
        (MAIN, current)
    );
}

#[test]
fn undo_keeps_the_exact_future_across_publication_and_truncation() {
    run_matrix(
        &Matrix::new("undo_publication", 8, 8),
        |seed, steps, trace| {
            let mut rng = Rng::new(seed);
            let limit = 1 + rng.index(3);
            let (home, clock) = home_keeping(limit);
            let ids = setup(&home);
            let editor = home.session(ids.editor).expect("editor");
            let peer = home.session(ids.editor).expect("peer");
            let reader = home.session(ids.alice).expect("read only");
            let history = &editor;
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
                        "commit before undo"
                    } else {
                        "commit at undo"
                    },
                );
                let writer = if rng.chance(1, 2) { &editor } else { &peer };
                race((&home, &clock), writer, before, step as i64 * 10);
                let lines = history.history().lines().expect("lines");
                assert_eq!(lines.len(), (step + 1).min(limit));
                if step == 0 {
                    let origin = lines[0].line();
                    history.history().checkout(origin).expect("origin");
                    history
                        .history()
                        .bookmark(worth_query_host::BookmarkOp::Create("saved"))
                        .expect("pin");
                    history.history().checkout(MAIN).expect("main");
                }
                if step >= limit {
                    let marks = history.history().bookmarks().expect("marks");
                    let mark = &marks[0];
                    assert_eq!(
                        history.history().checkout(mark.origin()).expect("retired"),
                        HistoryStep::TruncatedBoundary
                    );
                    let previous = head(&editor);
                    let future = edit(&peer, 100 + step as i64);
                    assert_eq!(
                        position(
                            history
                                .history()
                                .undo(&editor.branch_head().expect("observe history head"))
                                .expect("rewind")
                        ),
                        (MAIN, previous)
                    );
                    let snapshot = history.history().lines().expect("before viewer");
                    let observed = editor.branch_head().expect("rewound head");
                    let choices = history.history().futures(&observed).expect("choices");
                    let main = choices.iter().find(|o| o.line() == MAIN).expect("in place");
                    assert!(matches!(
                        reader.history().bookmark(worth_query_host::BookmarkOp::Goto("saved")),
                        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
                    assert!(matches!(
                        reader.history().bookmark(worth_query_host::BookmarkOp::Remove("saved")),
                        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
                    assert_eq!(reader.current_branch().expect("unmoved"), MAIN);
                    assert_eq!(head(&reader), previous);
                    assert_eq!(history.history().bookmarks().expect("unchanged"), marks);
                    assert_eq!(history.history().lines().expect("no new lines"), snapshot);
                    assert_eq!(
                        history.history().futures(&observed).expect("same tip"),
                        choices
                    );
                    let redone = if rng.chance(1, 2) {
                        history.history().redo(&observed)
                    } else {
                        peer.history().redo_to(main)
                    };
                    assert_eq!(position(redone.expect("redo")), (MAIN, future));
                    let returned = history
                        .history()
                        .bookmark(worth_query_host::BookmarkOp::Goto("saved"))
                        .expect("return via pin")
                        .expect("goto step");
                    assert_eq!(
                        position(returned),
                        (editor.current_branch().expect("new line"), mark.commit())
                    );
                    assert_eq!(head(&peer), future);
                    history.history().checkout(MAIN).expect("return");
                }
            }
            history
                .history()
                .bookmark(worth_query_host::BookmarkOp::Remove("saved"))
                .expect("remove via pin");
            assert!(history.history().bookmarks().expect("empty").is_empty());
        },
    );
}

#[test]
fn redo_selection_checks_the_offered_head_after_a_racing_edit() {
    run_matrix(
        &Matrix::new("redo_selection", 4, 3),
        |seed, steps, trace| {
            let mut rng = Rng::new(seed);
            let (home, clock) = home_keeping(3);
            let ids = setup(&home);
            let session = home.session(ids.editor).expect("editor");
            let history = session.history();
            edit(&session, 1);
            history
                .undo(&session.branch_head().expect("edited"))
                .expect("undo");
            let from = session.branch_head().expect("rewound");
            let line = history.lines().expect("lines")[0].line();
            let peer = Arc::new(home.session(ids.editor).expect("peer"));
            peer.history().checkout(line).expect("keeper");
            edit(&peer, 2);
            let offer = || {
                history
                    .futures(&from)
                    .expect("choices")
                    .into_iter()
                    .find(|o| o.line() == line)
                    .expect("ahead")
            };
            let first = rng.index(3);
            for step in 0..steps {
                let reading = (first + step) % 3;
                trace.op(step, format!("move target at clock reading {reading}"));
                let shown = peer.branch_head().expect("offered position");
                let delayed = offer();
                let writer = peer.clone();
                let (send, receive) = mpsc::channel();
                clock.arm(reading, move || {
                    send.send(edit(&writer, 3 + step as i64))
                        .expect("report edit");
                });
                let result = history.redo_to(&delayed);
                let moved = receive.try_recv().expect("peer edited during redo_to");
                assert_ne!(moved, shown.head());
                let error = result.expect_err("stale selection");
                assert_eq!(error.code(), "REL_HEAD_MOVED");
                assert_eq!(error.head_moved_branch(), Some(line));
                assert_eq!(session.branch_head().expect("still on source"), from);

                let head = peer.branch_head().expect("new position");
                assert_eq!(
                    history.redo_to(&offer()).expect("fresh selection"),
                    HistoryStep::Selected { line, head }
                );
                history.checkout(MAIN).expect("return to source");
            }
        },
    );
}

/// Another session steps back too at the first publication an undo makes,
/// and may edit past it or stand on the line it finds kept.
fn undo_together(home: &Home<Vault>, session: &Session<Vault>, rng: &mut Rng, amount: i64) {
    let parent = head(session);
    let landing = edit(session, amount);
    let future = edit(session, amount + 1);
    let (edits, visits) = (rng.chance(1, 2), rng.chance(1, 2));
    let peer = home.session(session.principal()).expect("peer");
    let viewer = Arc::new(home.session(session.principal()).expect("viewer"));
    let visiting = Arc::clone(&viewer);
    let (send, receive) = mpsc::channel();
    let once = AtomicBool::new(true);
    let interleave = move || {
        if once.swap(false, Ordering::SeqCst) {
            if visits {
                let kept = visiting.history().lines().expect("lines");
                let kept = kept.last().expect("a line holds the future").line();
                assert_eq!(
                    position(visiting.history().checkout(kept).expect("visit")),
                    (kept, future)
                );
            }
            let undone = peer
                .history()
                .undo(&peer.branch_head().expect("observe history head"))
                .expect("peer undo");
            let edited = edits.then(|| edit(&peer, amount + 2));
            send.send((undone, edited)).expect("report");
        }
    };
    let _listener = worth_query_ops::OpsHome::new(home)
        .home_work(interleave)
        .expect("first publication");
    let undone = session
        .history()
        .undo(&session.branch_head().expect("observe history head"))
        .expect("undo");
    let (raced, edited) = receive.try_recv().expect("race fired");
    let moved = head(session);
    // End in-place redo. Only a kept line can now recover the future.
    let current = edit(session, amount + 3);
    let history = &session;
    let lines = history.history().lines().expect("lines");
    let holds = |line: BranchId| {
        session
            .pin_at(worth_query_host::PinTarget::Branch(line))
            .expect("line")
            .commit()
            == future
    };
    let kept = lines.iter().find(|line| holds(line.line()));
    let kept = kept.expect("the undone future is still kept").line();
    assert_eq!(
        position(history.history().checkout(kept).expect("the future")),
        (kept, future)
    );
    if visits {
        assert_eq!(viewer.current_branch().expect("the visited line"), kept);
        assert_eq!(head(&viewer), future);
    }
    // Each undo took its own step.
    assert_eq!(
        (position(undone), position(raced)),
        ((MAIN, landing), (MAIN, parent))
    );
    assert_eq!(moved, edited.unwrap_or(parent));
    assert_eq!(
        position(history.history().checkout(MAIN).expect("main")),
        (MAIN, current)
    );
}

#[test]
fn sessions_undoing_together_never_lose_the_undone_future() {
    run_matrix(&Matrix::new("undo_together", 8, 6), |seed, steps, trace| {
        let mut rng = Rng::new(seed);
        let (home, _) = home_keeping(1 + rng.index(3));
        let ids = setup(&home);
        let editor = home.session(ids.editor).expect("editor");
        for step in 0..steps {
            trace.op(step, "two undos");
            undo_together(&home, &editor, &mut rng, step as i64 * 10);
        }
    });
}

/// The id an undo gives the line it keeps is taken by a branch opened
/// elsewhere while the undo is being decided.
#[test]
fn an_undo_decided_beside_another_fork_still_keeps_its_future() {
    run_matrix(
        &Matrix::new("undo_beside_fork", 8, 4),
        |seed, steps, trace| {
            let mut rng = Rng::new(seed);
            let (home, clock) = home_keeping(1 + rng.index(3));
            let ids = setup(&home);
            let editor = home.session(ids.editor).expect("editor");
            let elsewhere = editor.branches().create("elsewhere").expect("fork");
            for step in 0..steps {
                trace.op(step, "pin while deciding");
                let parent = head(&editor);
                let future = edit(&editor, step as i64 * 10);
                let peer = home.session(ids.editor).expect("peer");
                peer.branches().switch(elsewhere).expect("elsewhere");
                // After the front door, the next reading judges the undone rows.
                let observed = editor.branch_head().expect("observe history head");
                clock.arm(1, move || {
                    let name = format!("pin {step}");
                    peer.history()
                        .bookmark(worth_query_host::BookmarkOp::Create(&name))
                        .expect("pin");
                });
                let history = &editor;
                assert_eq!(
                    position(history.history().undo(&observed).expect("undo")),
                    (MAIN, parent)
                );
                let pin = history.history().bookmarks().expect("pins")[step].pin();
                let kept = history.history().lines().expect("lines");
                let kept = kept.last().expect("keeper").line();
                assert!(pin < kept, "the pin opened first");
                let current = edit(&editor, step as i64 * 10 + 1);
                assert_eq!(
                    position(history.history().checkout(kept).expect("future")),
                    (kept, future)
                );
                assert_eq!(
                    position(history.history().checkout(MAIN).expect("main")),
                    (MAIN, current)
                );
            }
        },
    );
}
