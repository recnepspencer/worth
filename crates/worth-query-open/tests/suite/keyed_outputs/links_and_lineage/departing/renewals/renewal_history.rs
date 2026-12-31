use super::*;

#[test]
fn adopting_a_gesture_keeps_the_renewed_root_and_live_successors() {
    for join in [false, true] {
        let w = live_successors(join);
        let gesture = w.s.begin_gesture().unwrap();
        for mode in [2, 3] {
            gesture
                .act(
                    Run::fresh(gesture.pin().unwrap().principal(), Ship {}),
                    |d, _| d.set(w.order, Order::MODE, mode),
                )
                .and_then(Acted::executed)
                .unwrap();
        }
        let expected = histories(&gesture.pin().unwrap()).unwrap();
        gesture.adopt(None).unwrap();
        assert_eq!(current(&w.s), expected);
    }
}

#[test]
fn a_reviewed_revert_restores_the_renewed_root_beside_its_live_parts() {
    let w = live_successors(false);
    w.mode(2).unwrap();
    w.mode(3).unwrap();
    let expected = current(&w.s);
    w.mode(4).unwrap();
    let b = w.s.branches();
    let review = b
        .review(worth_query_host::ReviewTarget::Revert(
            w.s.pin().unwrap().commit(),
        ))
        .unwrap();
    let candidate = review.with_candidate(|v| histories(v)).unwrap();
    assert_eq!(candidate, expected);
    review.commit(None, None).unwrap();
    assert_eq!(current(&w.s), expected);
}

#[test]
fn a_disjoint_slot_can_renew_a_root_consumed_in_the_same_commit() {
    for join in [false, true] {
        let w = live_successors(join);
        let original = current(&w.s);
        w.mode(5).unwrap();
        let now = current(&w.s);
        assert_ne!(now[0].name, original[0].name);
        assert_ne!(now[0].entity, original[0].entity);
        assert_eq!(now.len(), if join { 2 } else { 3 });
        assert!(now[1..]
            .iter()
            .all(|p| p.parents.contains(&original[0].name)));
    }
}
