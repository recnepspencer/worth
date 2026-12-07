//! Two product references sharing one Relational branch: the one that undid
//! last selects the branch's live head, also when the Home reopens.
use super::super::world::*;
use super::{close, enable_key, opened, referenced};
use worth_query_host::facade::PreviewMode;

const RIGHT: &str = KEYS[1];

#[test]
fn undo_then_reopen_keeps_the_live_head_of_a_branch_shared_by_two_references() {
    let path = super::super::directory();
    {
        let world = opened(Some(&path), true);
        let owner = world.session(OWNER);
        enable_key(&owner, RIGHT, false).expect("main releases its grant");
        assert_eq!(referenced(&world, RIGHT), 0);

        // A read-overlay preview reuses main's Relational branch exactly.
        let preview = world
            .home
            .fork_preview("shared", PreviewMode::ReadOverlay)
            .expect("the read overlay shares main's branch");
        assert_eq!(
            referenced(&world, RIGHT),
            0,
            "sharing the branch adds nothing"
        );

        let steps = owner.undo();
        steps
            .undo(steps.cursor().unwrap().head)
            .expect("main undoes the release");
        assert_eq!(
            referenced(&world, RIGHT),
            1,
            "the shared branch's live head enables the grant again"
        );
        drop(steps);
        drop(owner);
        drop(preview);
        close(world);
    }
    // The shared reference still pins the released head, at an older
    // generation than main's undo; the rebuild selects main's live head.
    let reopened = opened(Some(&path), false);
    assert_eq!(referenced(&reopened, RIGHT), 1);
    assert!(
        super::cut(&reopened, "b2").is_ok(),
        "a fork of the live head inherits one grant of two"
    );
    assert_eq!(referenced(&reopened, RIGHT), 2);
}
