use super::{bolt, editor_home, head_y, set_y};
#[test]
fn redo_on_a_keeper_never_offers_its_rewound_parent() {
    let (_home, session) = editor_home();
    let part = bolt(&session);
    set_y(&session, part, 1);
    set_y(&session, part, 2);
    let history = session.history();
    history.undo().unwrap();
    let keeper = history.lines().unwrap()[0].line();
    history.undo().unwrap();
    history.checkout_history(keeper).unwrap();
    history.undo().unwrap();
    assert_eq!(history.redo_choices().unwrap(), [keeper]);
    history.redo().unwrap();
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
                session.history().undo().unwrap();
            }
            draft.set(part, super::Part::Y, 3)
        })
    };
    assert!(matches!(write().unwrap(), Acted::Executed(..)));
    assert!(matches!(write().unwrap(), Acted::Replayed { .. }));
    assert_eq!(attempts, 2);
    assert_eq!(head_y(&session, part), 3);
}
