//! Row 3: two editors of one workspace never undo past each other.
use worth_query_host::facade::undo::UndoWatchEvent;

use super::*;

#[test]
fn a_stale_undo_refuses_and_leaves_the_other_editors_commit() {
    on_each_medium("editors", |desk| {
        let studio = desk.session().into_owned();
        let mcp = desk.session().into_owned();
        let mut watch = studio.undo().watch().expect("the watch opens");
        assert_eq!(watch.try_recv(), None, "nothing changed yet");

        studio
            .with_step_label("Studio: receive")
            .expect("a label")
            .try_with_session(|session| session.run(stock_edit("bolt", Edit::Receive(5))))
            .expect("the studio edits");
        let seen = studio.undo().cursor().expect("the cursor reads");
        assert!(matches!(
            watch.try_recv(),
            Some(UndoWatchEvent::CursorChanged(cursor)) if cursor == seen
        ));

        mcp.with_step_label("MCP: adjust")
            .expect("a label")
            .try_with_session(|session| session.run(stock_edit("bolt", Edit::Receive(-2))))
            .expect("the agent edits");
        let refused = studio.undo().undo(seen.head);
        let Err(UndoDenial::HeadMoved { expected, actual }) = refused else {
            panic!("a stale undo refuses: {refused:?}");
        };
        assert_eq!(expected, seen.head);
        assert_eq!(actual.generation(), seen.head.generation() + 1);
        assert_eq!(desk.on_hand("bolt"), 103, "the agent's edit stands");

        let Some(UndoWatchEvent::CursorChanged(fresh)) = watch.try_recv() else {
            panic!("the studio learns of the agent's commit");
        };
        assert_eq!(fresh.head, actual);
        assert_eq!(fresh.current_label.as_deref(), Some("MCP: adjust"));
        assert_eq!(watch.try_recv(), None, "a refusal changes nothing");

        let undone = studio
            .undo()
            .undo(fresh.head)
            .expect("a fresh token undoes");
        assert_eq!(desk.on_hand("bolt"), 105);
        assert!(matches!(
            watch.try_recv(),
            Some(UndoWatchEvent::CursorChanged(cursor)) if cursor == undone.cursor
        ));
        drop(watch);
        drop((studio, mcp));
    });
}

#[test]
fn a_token_from_another_home_refuses_without_moving() {
    let first = Desk::open(None);
    let second = Desk::open(None);
    for desk in [&first, &second] {
        desk.labelled("Receive", "bolt", Edit::Receive(1));
    }
    let foreign = second.cursor().head;
    let own = first.cursor().head;
    assert_eq!(
        foreign.generation(),
        own.generation(),
        "equal histories number alike"
    );
    assert_ne!(foreign, own, "a token names its Home");
    let refused = first.undo(foreign);
    assert!(
        matches!(refused, Err(UndoDenial::HeadMoved { actual, .. }) if actual == own),
        "{refused:?}"
    );
    assert_eq!(first.cursor().head, own, "nothing moved");
    assert_eq!(first.on_hand("bolt"), 101);
}
