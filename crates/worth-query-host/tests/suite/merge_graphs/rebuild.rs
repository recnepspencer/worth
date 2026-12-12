//! The same order built in an independent Home using only an ordinary
//! action, without any branch history, merge or previous graph.
use super::*;

fn fresh(left: i64, right: i64) -> (Subject, Vec<EntityName>) {
    let (_home, s, state) = setup();
    let order = edit(&s, |w| {
        let order = w.insert(Order { number: 1 })?;
        w.insert(Line {
            order,
            amount: left,
        })?;
        w.insert(Line {
            order,
            amount: right,
        })?;
        graph(w, order, left + right)?;
        Ok(order)
    });
    let names = check(&s.pin().unwrap(), order, left + right);
    assert!(state.lock().unwrap().calls.is_empty());
    (order, names)
}

#[test]
fn independent_edits_and_both_choices_match_a_fresh_action() {
    // Sweep creation and retirement on both sides of the threshold.
    for seed in 0..64_u64 {
        let left = 3 + i64::try_from(seed % 7).unwrap();
        let mut right = 3 + i64::try_from((seed / 7) % 7).unwrap();
        let conflict = !seed.is_multiple_of(3);
        if conflict && left == right {
            right = if left == 9 { 3 } else { left + 1 };
        }
        let (_home, s, state) = setup();
        let (order, [a, b]) = super::seed(&s, 1);
        let source = s.branches().create("lines").unwrap();
        revise(&s, order, a, Some(left), left + 2);
        s.branches().switch(source).unwrap();
        if conflict {
            revise(&s, order, a, Some(right), right + 2);
        } else {
            revise(&s, order, b, Some(right), right + 1);
        }
        s.branches().switch(MAIN).unwrap();
        let mut choices = Resolutions::new();
        let merged = if conflict {
            let initial = s.branches().preview_merge(source, &choices).unwrap();
            assert_eq!(initial.conflicts().len(), 1, "seed {seed}");
            let side = if seed % 3 == 1 {
                Side::Source
            } else {
                Side::Target
            };
            choices.choose(&initial.conflicts()[0], side);
            (if side == Side::Source { right } else { left }, 2)
        } else {
            (left, right)
        };
        let (reference, expected) = fresh(merged.0, merged.1);
        assert_eq!(reference, order, "seed {seed}");
        let review = s.branches().preview_merge(source, &choices).unwrap();
        let proposed = review.candidate(&s).unwrap().unwrap();
        let sum = merged.0 + merged.1;
        assert_eq!(check(&proposed, order, sum), expected, "seed {seed}");
        s.branches()
            .merge_branch(source, &choices, Some(review.digest()), None)
            .unwrap();
        let pin = s.pin().unwrap();
        assert_eq!(
            (pin.row(a).unwrap().amount, pin.row(b).unwrap().amount),
            merged,
            "seed {seed}"
        );
        assert_eq!(check(&pin, order, sum), expected, "seed {seed}");
        assert_eq!(state.lock().unwrap().calls, [order, order], "seed {seed}");
    }
}
