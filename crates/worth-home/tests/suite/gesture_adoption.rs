//! Adopting a gesture lands exactly the gesture it read: a commit to the
//! gesture, or the gesture being cancelled and another opened, while the
//! adoption seals refuses it, so no gesture commit is lost and no other
//! gesture is closed.

use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use worth_home::{Home, ReplayActor};
use worth_id::{BranchId, EntityId};
use worth_relational::{Error, MAIN};
use worth_value::Value;

use super::fixture::{labelled, racing_home, text, LABEL};

fn set_rank(home: &Home, branch: BranchId, node: EntityId, rank: i64) {
    home.act(branch, |tx| {
        tx.put(node, LABEL, vec![text("n"), Value::Int(rank)])
    })
    .unwrap();
}

fn rank(home: &Home, node: EntityId) -> Option<Value> {
    let fields = home.begin(MAIN, None).unwrap().get(node, LABEL).unwrap();
    fields.map(|fields| fields[1].clone())
}

/// A home whose next armed adoption races `race(home, gesture, node)`,
/// with a node labelled at rank 1 on `MAIN` and an open gesture over
/// `MAIN` that set it to rank 2.
fn racing_adoption(
    race: impl Fn(&Home, BranchId, EntityId) + Send + Sync + 'static,
) -> (Home, BranchId, EntityId, Arc<std::sync::atomic::AtomicBool>) {
    let opened: Arc<OnceLock<(BranchId, EntityId)>> = Arc::new(OnceLock::new());
    let seen = opened.clone();
    let (home, armed) = racing_home(move |home| {
        let (gesture, node) = *seen.get().expect("the gesture is open");
        race(home, gesture, node);
    });
    let node = labelled(&home, "n", 1);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    set_rank(&home, gesture, node, 2);
    assert!(opened.set((gesture, node)).is_ok());
    armed.store(true, Ordering::SeqCst);
    (home, gesture, node, armed)
}

#[test]
fn a_gesture_commit_racing_its_adoption_refuses_the_adoption() {
    let (home, gesture, node, armed) = racing_adoption(|home, gesture, node| {
        set_rank(home, gesture, node, 3);
    });
    let refused = home.adopt_gesture(gesture, ReplayActor::System, None);
    assert!(!armed.load(Ordering::SeqCst), "the race ran");
    assert_eq!(refused.unwrap_err(), Error::HeadMoved { branch: gesture });
    assert_eq!(rank(&home, node), Some(Value::Int(1)));
    home.adopt_gesture(gesture, ReplayActor::System, None)
        .unwrap();
    assert_eq!(
        rank(&home, node),
        Some(Value::Int(3)),
        "a fresh adoption lands the raced gesture commit"
    );
}

#[test]
fn a_gesture_replaced_while_it_is_adopted_is_not_adopted() {
    let reopened: Arc<OnceLock<BranchId>> = Arc::new(OnceLock::new());
    let opened = reopened.clone();
    let (home, gesture, node, armed) = racing_adoption(move |home, gesture, _| {
        home.cancel_gesture(gesture).unwrap();
        assert!(opened.set(home.begin_gesture(MAIN, None).unwrap()).is_ok());
    });
    let refused = home.adopt_gesture(gesture, ReplayActor::System, None);
    assert!(!armed.load(Ordering::SeqCst), "the race ran");
    assert_eq!(refused.unwrap_err(), Error::HeadMoved { branch: gesture });
    assert_eq!(rank(&home, node), Some(Value::Int(1)));
    let replacement = *reopened.get().unwrap();
    assert_eq!(
        home.begin_gesture(MAIN, None).unwrap_err(),
        Error::GestureActive(replacement),
        "the replacement gesture is still open"
    );
}
