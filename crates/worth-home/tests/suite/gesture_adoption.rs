//! Adopting a gesture lands exactly the gesture it read: a commit to the
//! gesture, or the gesture being cancelled and another opened, while the
//! adoption seals refuses it, so no gesture commit is lost and no other
//! gesture is closed.

use worth_home::{Home, ReplayActor};
use worth_id::{BranchId, EntityId};
use worth_relational::{Error, MAIN};
use worth_value::Value;

use super::fixture::{home, labelled, text, LABEL};

fn set_rank(home: &Home, branch: BranchId, node: EntityId, rank: i64) {
    home.act(branch, |tx| {
        tx.put(node, LABEL, vec![text("n"), Value::Int(rank)])
    })
    .unwrap();
}

fn rank(home: &Home, branch: BranchId, node: EntityId) -> Option<Value> {
    let fields = home.begin(branch, None).unwrap().get(node, LABEL).unwrap();
    fields.map(|fields| fields[1].clone())
}

fn open_drag() -> (Home, BranchId, EntityId) {
    let home = home();
    let node = labelled(&home, "n", 1);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    set_rank(&home, gesture, node, 2);
    (home, gesture, node)
}

#[test]
fn a_gesture_commit_racing_its_adoption_refuses_the_adoption() {
    let (home, gesture, node) = open_drag();
    // The note runs after adoption has read the source, even when every
    // producer answer can be reused.
    let refused = home.adopt_gesture(
        gesture,
        ReplayActor::System,
        Some(&mut |_| {
            set_rank(&home, gesture, node, 3);
            Ok(())
        }),
    );
    assert_eq!(rank(&home, gesture, node), Some(Value::Int(3)));
    assert_eq!(
        refused.unwrap_err(),
        Error::HeadMoved {
            branch: gesture,
            heads: None
        }
    );
    assert_eq!(rank(&home, MAIN, node), Some(Value::Int(1)));
    home.adopt_gesture(gesture, ReplayActor::System, None)
        .unwrap();
    assert_eq!(
        rank(&home, MAIN, node),
        Some(Value::Int(3)),
        "a fresh adoption lands the raced gesture commit"
    );
}

#[test]
fn a_gesture_replaced_while_it_is_adopted_is_not_adopted() {
    let (home, gesture, node) = open_drag();
    let mut reopened = None;
    let refused = home.adopt_gesture(
        gesture,
        ReplayActor::System,
        Some(&mut |_| {
            home.cancel_gesture(gesture)?;
            reopened = Some(home.begin_gesture(MAIN, None)?);
            Ok(())
        }),
    );
    assert_eq!(
        refused.unwrap_err(),
        Error::HeadMoved {
            branch: gesture,
            heads: None
        }
    );
    assert_eq!(rank(&home, MAIN, node), Some(Value::Int(1)));
    let replacement = reopened.expect("the race opened a replacement gesture");
    assert_eq!(
        home.begin_gesture(MAIN, None).unwrap_err(),
        Error::GestureActive(replacement),
        "the replacement gesture is still open"
    );
}
