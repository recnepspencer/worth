//! A workspace gesture's commits never sync the media; adopting it syncs
//! once, as its author's own write; cancelling it leaves the parent untouched.

use crate::suite::fixture::cad;
use worth_query_host::{Acted, GrantTarget, Run, SnapshotRead};
use worth_query_ops::OpsSessionExt;

use super::fixture::{editor_home, grant, principal, text, InsertPart, EDITOR, SCOPE, VIEWER};

/// The parent already holds the gesture's value, so adopting changes no
/// cell. It is still the author's write: landing it without the write
/// right would confirm a guessed value.
#[test]
fn adopting_a_value_the_parent_already_holds_still_needs_its_write_right() {
    for revoked in [false, true] {
        let (home, session) = editor_home();
        let (bolt, _) = session
            .act(Run::fresh(InsertPart {
                scope: None,
                name: text("bolt"),
                x: 0,
                y: 0,
            }))
            .and_then(Acted::executed)
            .unwrap();
        let author = principal(&home, "author", EDITOR);
        let author = home.session(author).unwrap();
        let gesture = author.begin_gesture().unwrap();
        gesture
            .act(Run::fresh(crate::suite::fixture::SetPartX {
                part: bolt,
                x: 5,
            }))
            .and_then(Acted::executed)
            .unwrap();
        session
            .act(Run::fresh(crate::suite::fixture::SetPartX {
                part: bolt,
                x: 5,
            }))
            .and_then(Acted::executed)
            .unwrap();
        if revoked {
            let scope = GrantTarget::Scope(SCOPE);
            grant(&home, ("author", author.principal()), VIEWER, scope);
        }
        let head = session.pin().unwrap().commit();
        let adopted = gesture.adopt(None);
        if revoked {
            assert!(
                matches!(adopted, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
                "{adopted:?}"
            );
            assert_eq!(session.pin().unwrap().commit(), head);
        } else {
            adopted.unwrap();
        }
    }
}

#[test]
fn gesture_cancelled_during_unrelated_unwind_keeps_the_home_writable() {
    let (home, session) = editor_home();
    let gesture = session.begin_gesture().unwrap();
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _gesture = gesture;
        panic!("abandon the drag");
    }));
    assert!(failed.is_err());
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .census()
            .unwrap()
            .workspace_gestures,
        0
    );
    session
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap();
    drop(session);
    home.close().unwrap();
}

#[test]
fn sixty_drag_commits_sync_nothing_and_adoption_syncs_once() {
    let (home, session) = editor_home();
    let (bolt, _) = session
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let gesture = session.begin_gesture().unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    for x in 1..=60 {
        gesture
            .act(Run::fresh(crate::suite::fixture::SetPartX {
                part: bolt,
                x,
            }))
            .and_then(Acted::executed)
            .unwrap();
    }
    let dragged = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&before);
    assert_eq!(dragged.syncs(), 0, "{dragged:?}");
    assert_eq!(gesture.pin().unwrap().view(bolt).unwrap().x, 60);
    assert_eq!(
        session.pin().unwrap().view(bolt).unwrap().x,
        0,
        "the parent does not see the drag yet"
    );
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    gesture.adopt(None).unwrap();
    let adopted = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&before);
    assert_eq!((adopted.syncs(), adopted.atomic_replaces), (2, 0));
    assert_eq!(session.pin().unwrap().view(bolt).unwrap().x, 60);
}

#[test]
fn memory_only_drag_preserves_the_directory_and_recovers_as_one_undo_step() {
    use super::directory_open::{image, in_directory};
    use super::fixture::{config, Cad};

    use worth_query_open::DirectoryMode;

    in_directory("drag", |path| {
        let open = |mode| {
            cad(worth_query_open::HomeBuilder::<Cad>::directory(
                path,
                mode,
                config(),
            ))
            .open()
            .unwrap()
            .0
        };
        let home = open(DirectoryMode::CreateOnly);
        let who = principal(&home, "editor", EDITOR);
        let session = home.session(who).unwrap();
        let (bolt, _) = session
            .act(Run::fresh(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("bolt"),
                x: 0,
                y: 0,
            }))
            .and_then(Acted::executed)
            .unwrap();
        let directory = path.parent().unwrap();
        let files = image(directory);
        let before = worth_query_ops::OpsHome::new(&home).media_counters();
        let gesture = session.begin_gesture().unwrap();
        for x in [3, 6, 9] {
            gesture
                .act(Run::fresh(crate::suite::fixture::SetPartX {
                    part: bolt,
                    x,
                }))
                .and_then(Acted::executed)
                .unwrap();
            assert_eq!(image(directory), files);
        }
        let ticks = worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&before);
        assert_eq!(
            (
                ticks.writes,
                ticks.write_bytes,
                ticks.syncs(),
                ticks.atomic_replaces,
                ticks.truncations,
                ticks.removals
            ),
            (0, 0, 0, 0, 0, 0)
        );
        let receipt = gesture.adopt(Some("Move bolt")).unwrap();
        drop(session);
        home.close().unwrap();
        drop(home);

        let reopened = open(DirectoryMode::ExistingOnly);
        let session = reopened.session(who).unwrap();
        assert_eq!(session.pin().unwrap().view(bolt).unwrap().x, 9);
        let log = session.commit_log(None, 1).unwrap();
        let adopted = log.records().first().unwrap();
        assert_eq!(Some(adopted.commit()), receipt.commit());
        assert_eq!(adopted.summary(), "Move bolt");
        session
            .history()
            .undo(&session.branch_head().unwrap())
            .unwrap();
        assert_eq!(session.pin().unwrap().view(bolt).unwrap().x, 0);
    });
}

#[test]
fn cancelled_and_dropped_gestures_leave_the_parent_untouched() {
    let (home, session) = editor_home();
    let (bolt, _) = session
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let gesture = session.begin_gesture().unwrap();
    gesture
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: bolt,
            x: 5,
        }))
        .and_then(Acted::executed)
        .unwrap();
    gesture.cancel().unwrap();
    {
        let dropped = session.begin_gesture().unwrap();
        dropped
            .act(Run::fresh(crate::suite::fixture::SetPartX {
                part: bolt,
                x: 6,
            }))
            .and_then(Acted::executed)
            .unwrap();
    }
    assert_eq!(session.pin().unwrap().view(bolt).unwrap().x, 0);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .census()
            .unwrap()
            .workspace_gestures,
        0
    );
}
