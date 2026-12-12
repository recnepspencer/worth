use super::{
    bank, floor, pocket, replace_hold, session, total, Ability, Error, Resolutions, HUB, MAIN,
    NORTH, SOUTH, TELLER,
};
use worth_query_host::MergeReview;

fn denied(branch: worth_id::BranchId) -> worth_authz::Error {
    worth_authz::Error::RowsOutOfReach {
        ability: Ability::Read,
        branch,
        unreachable: 1,
    }
}

#[test]
fn write_only_twins_never_get_a_balance_oracle_even_on_an_equal_write() {
    for cents in [40, 100] {
        let (home, teller) = bank();
        let p = pocket(&teller, NORTH, cents);
        let blind = session(&home, "blind", &[NORTH], &[Ability::Write]);
        for amount in [0, -60] {
            let result = replace_hold(&blind, p.left, amount);
            // The typed edit checks visibility of the supplied child first.
            assert!(matches!(result, Err(Error::NotFound(id)) if id == p.left.id()));
        }
        assert_eq!(total(&teller, &p), i128::from(cents));
        let result = replace_hold(&teller, p.left, -60);
        if cents == 40 {
            floor(result);
        } else {
            result.unwrap();
        }
    }
}

fn limited_review(hidden: i64, visible: i64) -> Result<MergeReview, Error> {
    let (home, teller) = bank();
    let reviewer = session(&home, "limited", &[NORTH, HUB], TELLER);
    let north = pocket(&teller, NORTH, 100);
    let south = pocket(&teller, SOUTH, 100);
    let branches = teller.branches();
    let fork = branches.create("other").unwrap();
    branches.switch(fork).unwrap();
    replace_hold(&teller, north.right, visible).unwrap();
    replace_hold(&teller, south.right, hidden).unwrap();
    let source = teller.pin().unwrap().commit();
    branches.switch(MAIN).unwrap();
    for p in [&north, &south] {
        replace_hold(&teller, p.left, -60).unwrap();
    }
    let choices = Resolutions::new();
    let review = reviewer.branches().preview_merge(fork, &choices);
    if let Ok(review) = &review {
        // Changing the hidden write changes the content-addressed source.
        // Only the exact heads, bases and home may affect this empty plan.
        let target = teller.pin().unwrap().commit();
        let bases = branches.divergence(fork).unwrap().bases;
        let mut plan = worth_merge::MergePlan::new(target, source, &bases);
        plan.resolve(b"worth.relational.merge_plan.home", &super::HOME.to_bytes())
            .unwrap();
        assert_eq!(review.digest(), plan.digest());
    }
    let landed = reviewer.branches().merge_branch(fork, &choices, None, None);
    assert!(
        matches!(landed, Err(Error::Authz(ref error)) if **error == denied(fork)),
        "{landed:?}"
    );
    assert_eq!(total(&teller, &north), 40);
    review
}

#[test]
fn disclosure_twins_hide_a_failing_class_without_masking_a_visible_violation() {
    for hidden in [-60, -40] {
        floor(limited_review(hidden, -60));
    }
    let failing = limited_review(-60, -40).unwrap();
    let lawful = limited_review(-40, -40).unwrap();
    assert!(lawful.conflicts().is_empty());
    assert!(!lawful.landed().unwrap().is_empty());
    assert_ne!(failing.digest(), lawful.digest());
    assert_eq!(failing.conflicts(), lawful.conflicts());
    assert_eq!(failing.field_conflicts(), lawful.field_conflicts());
    assert_eq!(failing.fast_forward(), lawful.fast_forward());
    assert_eq!(failing.up_to_date(), lawful.up_to_date());
    assert_eq!(failing.landed(), lawful.landed());
    assert_eq!(failing.landed_values(), lawful.landed_values());
    assert_eq!(failing.landed_edges(), lawful.landed_edges());
    assert_eq!(failing.readiness(), lawful.readiness());
}
