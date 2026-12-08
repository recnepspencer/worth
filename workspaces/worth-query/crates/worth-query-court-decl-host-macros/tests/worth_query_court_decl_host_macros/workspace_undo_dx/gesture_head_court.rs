//! Gesture receipts and read pins carry the exact head for the next write.
use worth_query_host::facade::{WorkspaceGestureAdoption, WorthQuerySessionRunDenial};

use super::{named_gesture_court::create_side, *};

#[test]
fn named_adopt_receipts_drive_the_next_keyed_write() {
    for changed in [false, true] {
        let desk = Desk::open(None);
        let session = desk.session();
        let named = session.clone().on_branch(create_side(&session).branch());
        let base = named.undo().cursor().unwrap().head;
        let owned = named.clone().into_owned();
        let gesture = owned.begin_gesture("Receive stock").unwrap();
        if changed {
            gesture.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
        }
        let retired_head = gesture.with_session(|preview| {
            preview
                .snapshot(|snapshot| snapshot.head_token().unwrap().unwrap())
                .unwrap()
        });
        let receipt = gesture.adopt().map_err(|(_, denial)| denial).unwrap();
        assert_eq!(receipt.branch, named.branch());
        if changed {
            // Matching the adopted commit is insufficient on a different reference.
            assert_eq!(retired_head.selected_commit(), &receipt.commit);
        } else {
            assert_eq!(receipt.head_token(), base);
        }
        let edit = stock_edit("bolt", Edit::Receive(20));
        let key = u64::MAX;
        assert!(matches!(
            named.run_with_key_at_head(edit.clone(), &key, retired_head.expected_head()),
            Err(WorthQuerySessionRunDenial::HeadMoved)
        ));
        named
            .run_with_key_at_head(edit, &key, receipt.head_token().expected_head())
            .unwrap();
    }
}

#[test]
fn named_adopt_and_pin_heads_drive_the_next_undo() {
    for changed in [false, true] {
        let desk = Desk::open(None);
        let session = desk.session();
        let named = session.clone().on_branch(create_side(&session).branch());
        let base = named.undo().cursor().unwrap().head;
        let first = named.run(stock_edit("bolt", Edit::Receive(1))).unwrap();
        let first_commit = *first
            .receipt()
            .committed_product_publication()
            .composite_commit();
        drop(first);
        let owned = named.clone().into_owned();
        let gesture = owned.begin_gesture("Receive stock").unwrap();
        if changed {
            gesture.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
        }
        let settled = gesture
            .adopt_and_pin()
            .map_err(|(_, denial)| denial)
            .unwrap();
        let (receipt, snapshot) = match (changed, settled) {
            (true, WorkspaceGestureAdoption::AdoptedWithPin { receipt, snapshot })
            | (
                false,
                WorkspaceGestureAdoption::Unchanged {
                    receipt,
                    snapshot: Some(snapshot),
                    ..
                },
            ) => (receipt, snapshot),
            _ => panic!("expected a named-branch pin for changed={changed}"),
        };
        assert_eq!(receipt.branch, named.branch());
        let pinned_head = snapshot.head_token().unwrap().unwrap();
        assert_eq!(pinned_head, receipt.head_token());
        let undone = owned.undo().undo(pinned_head).unwrap();
        let expected_commit = if changed {
            &first_commit
        } else {
            base.selected_commit()
        };
        assert_eq!(undone.current_head.selected_commit(), expected_commit);
        assert_eq!(snapshot.head_token().unwrap(), Some(pinned_head));
    }
}

#[test]
fn serving_gesture_receipts_supply_the_adopted_or_preserved_head() {
    let desk = Desk::open(None);
    let owned = desk.session().into_owned();
    let gesture = owned.begin_gesture("Receive stock").unwrap();
    gesture.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
    let adopted = gesture.adopt().map_err(|(_, denial)| denial).unwrap();
    let unchanged = owned
        .begin_gesture("Inspect")
        .unwrap()
        .adopt_and_pin()
        .map_err(|(_, denial)| denial)
        .unwrap();
    let WorkspaceGestureAdoption::Unchanged {
        receipt,
        snapshot: Some(snapshot),
        ..
    } = unchanged
    else {
        panic!("expected a pin of the preserved serving head");
    };
    assert_eq!(receipt, adopted);
    assert_eq!(snapshot.head_token().unwrap(), Some(adopted.head_token()));
    assert_eq!(
        owned
            .undo()
            .undo(adopted.head_token())
            .unwrap()
            .previous_head,
        receipt.head_token()
    );
}
