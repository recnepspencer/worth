use super::{
    bank, floor, pocket, replace_hold, session, total, Ability, Error, HUB, MAIN, NORTH, SOUTH,
    TELLER,
};
use worth_query_host::{ConflictReview, EdgeChange, RowChange};
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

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
            assert!(matches!(result, Err(ref __e) if __e.not_found() == Some(p.left.id())));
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

fn limited_review(
    hidden: i64,
    visible: i64,
) -> Result<(ConflictReview<super::Bank>, Vec<RowChange>, Vec<EdgeChange>), Error> {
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
    let before = reviewer.pin().unwrap();
    let review = reviewer
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork));
    if let Ok(review) = &review {
        // Independently seal the two public branch identities, heads,
        // home and empty terms. No hidden value enters the transcript.
        use worth_id::{Derivation, Domain};
        let target = teller.pin().unwrap().commit();
        let plan = worth_relational::Resolutions::new()
            .plan(super::HOME, target, source, &[])
            .unwrap();
        let edits = Derivation::new(Domain::MergePlan)
            .framed(b"edits")
            .u64(0)
            .finish();
        let expected = Derivation::new(Domain::MergePlan)
            .framed(b"publication")
            .u64(worth_query_host::MAIN.get())
            .u64(fork.get())
            .fixed(&source.to_bytes())
            .fixed(plan.resolutions_digest().as_bytes())
            .fixed(&edits)
            .framed(b"exact")
            .fixed(&target.to_bytes())
            .u64(0)
            .framed(&[])
            .finish();
        assert_eq!(review.digest().unwrap().to_bytes(), expected);
    }
    let landed = reviewer.branches().merge_branch(fork, None, None);
    assert!(
        matches!(landed.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Authz(error)) if **error == denied(fork)),
        "{landed:?}"
    );
    assert_eq!(total(&teller, &north), 40);
    let review = review?;
    let (rows, edges) =
        review.with_candidate(|p| Ok((p.diff_from(&before)?, p.edge_diff_from(&before)?)))?;
    Ok((review, rows, edges))
}

#[test]
fn disclosure_twins_hide_a_failing_class_without_masking_a_visible_violation() {
    for hidden in [-60, -40] {
        floor(limited_review(hidden, -60));
    }
    let (failing, failing_rows, failing_edges) = limited_review(-60, -40).unwrap();
    let (lawful, lawful_rows, lawful_edges) = limited_review(-40, -40).unwrap();
    assert!(lawful.conflicts().is_empty());
    assert!(!lawful_rows.is_empty());
    assert_ne!(failing.digest().unwrap(), lawful.digest().unwrap());
    assert_eq!(failing.conflicts(), lawful.conflicts());
    assert_eq!(failing.fast_forward(), lawful.fast_forward());
    assert_eq!(failing.up_to_date(), lawful.up_to_date());
    assert_eq!(failing_rows, lawful_rows);
    assert_eq!(failing_edges, lawful_edges);
    assert_eq!(
        failing.readiness().unwrap().is_ready(),
        lawful.readiness().unwrap().is_ready()
    );
}
