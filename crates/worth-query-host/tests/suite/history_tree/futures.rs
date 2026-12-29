use super::{bolt, editor_home, head_y, set_y};
#[test]
fn redo_on_a_keeper_never_offers_its_rewound_parent() {
    let (_home, session) = editor_home();
    let part = bolt(&session);
    set_y(&session, part, 1);
    set_y(&session, part, 2);
    let history = session.history();
    history.undo(&session.expected_head().unwrap()).unwrap();
    let keeper = history.lines().unwrap()[0].line();
    history.undo(&session.expected_head().unwrap()).unwrap();
    history.checkout_history(keeper).unwrap();
    history.undo(&session.expected_head().unwrap()).unwrap();
    assert_eq!(
        history
            .redo_choices(&session.expected_head().unwrap())
            .unwrap()
            .iter()
            .map(|offer| offer.line())
            .collect::<Vec<_>>(),
        [keeper]
    );
    history.redo(&session.expected_head().unwrap()).unwrap();
    assert_eq!(head_y(&session, part), 2);
}

#[test]
fn a_keyed_write_restarts_after_undo_and_replays_only_the_landing() {
    use worth_query_host::{Acted, Run, RunKey};
    let (_home, session) = editor_home();
    let part = bolt(&session);
    set_y(&session, part, 1);
    let run = Run::Keyed {
        key: RunKey::unbounded([4; 32]),
        request: [5; 32],
    };
    let mut attempts = 0;
    let mut write = || {
        session.act::<super::Edit, _>(run, session.principal(), None, |draft| {
            attempts += 1;
            if attempts == 1 {
                session
                    .history()
                    .undo(&session.expected_head().unwrap())
                    .unwrap();
            }
            draft.set(part, super::Part::Y, 3)
        })
    };
    assert!(matches!(write().unwrap(), Acted::Executed(..)));
    assert!(matches!(write().unwrap(), Acted::Replayed { .. }));
    assert_eq!(attempts, 2);
    assert_eq!(head_y(&session, part), 3);
}

/// Advance a keeper beyond the current line's own redo tip, making it a
/// distinct selectable future.
fn ahead() -> (
    worth_query_host::Home<super::Cad>,
    super::Session<super::Cad>,
    super::Session<super::Cad>,
    worth_query_host::RedoOffer,
) {
    use worth_query_host::RedoKind;
    let (home, session) = editor_home();
    let part = bolt(&session);
    set_y(&session, part, 1);
    let history = session.history();
    history.undo(&session.expected_head().unwrap()).unwrap();
    let keeper = history.lines().unwrap()[0].line();
    let peer = home.session(session.principal()).unwrap();
    peer.history().checkout_history(keeper).unwrap();
    set_y(&peer, part, 2);
    let offer = history
        .redo_choices(&session.expected_head().unwrap())
        .unwrap()
        .into_iter()
        .find(|o| o.line() == keeper)
        .unwrap();
    assert_eq!(offer.kind(), RedoKind::AlreadyAhead);
    (home, session, peer, offer)
}

#[test]
fn selecting_an_advanced_keeper_publishes_nothing() {
    let (home, session, peer, offer) = ahead();
    let head = peer.expected_head().unwrap();
    let before = home.media_counters();
    assert_eq!(
        session.history().redo_to(&offer).unwrap(),
        super::HistoryStep::Selected {
            line: offer.line(),
            head
        }
    );
    assert_eq!(session.expected_head().unwrap(), head);
    assert_eq!(home.media_counters().since(&before).syncs(), 0);
}

#[test]
fn moved_target_refuses_the_offer_without_switching() {
    let (_home, session, peer, offer) = ahead();
    let from = session.expected_head().unwrap();
    let target = peer.expected_head().unwrap();
    peer.history().undo(&target).unwrap();
    assert!(
        matches!(session.history().redo_to(&offer), Err(super::Error::HeadMoved { branch }) if branch == offer.line())
    );
    assert_eq!(session.expected_head().unwrap(), from);
    peer.history().redo(&peer.expected_head().unwrap()).unwrap();
    assert_eq!(peer.expected_head().unwrap().head(), target.head());
    assert!(
        matches!(session.history().redo_to(&offer), Err(super::Error::HeadMoved { branch }) if branch == offer.line())
    );
    assert_eq!(session.expected_head().unwrap(), from);
}
