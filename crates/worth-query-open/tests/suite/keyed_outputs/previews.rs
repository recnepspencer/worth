//! A merged invoice can require rows that neither head holds.

use super::*;
use worth_query_decl::Ability;
use worth_query_host::{BranchId, Conflict};

fn divergent() -> (Session<Billing>, EntityRef<Invoice>, BranchId) {
    let (home, _, invoice) = start(&RamDisk::new());
    let rights = [EDITOR, &[Ability::Merge]].concat();
    let s = home.session(principal(&home, "reviewer", &rights)).unwrap();
    change(&s, invoice, Invoice::QUANTITY, 0).unwrap();
    let fork = s.branches().create("pending").unwrap();
    s.branches().switch(fork).unwrap();
    change(&s, invoice, Invoice::QUANTITY, 1).unwrap();
    s.branches().switch(MAIN).unwrap();
    (s, invoice, fork)
}

#[test]
fn a_new_line_colliding_with_a_target_claim_blocks_preview_and_merge() {
    let (s, _, fork) = divergent();
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
        d.insert(Invoice {
            quantity: 1,
            offset: 0,
            revision: 0,
            price: 7,
        })
    })
    .and_then(Acted::executed)
    .unwrap();
    let before = lines(&s);
    let review = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(
        matches!(review.conflicts(), [Conflict::Policy { .. }]),
        "{:?}",
        review.conflicts()
    );
    assert!(review.with_candidate(|_| Ok(())).is_err());
    let actual = s.branches().merge_branch(fork, None, None);
    assert!(
        matches!(actual.map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::Relational(inner))
        if matches!(*inner, worth_relational::Error::Law { law: worth_value::GraphBreach::Uniqueness, .. }))
    );
    assert_eq!(lines(&s), before);
}

#[test]
fn a_new_charge_refused_by_its_reader_blocks_preview_and_merge() {
    let (s, invoice, fork) = divergent();
    change(&s, invoice, Invoice::PRICE, 0).unwrap();
    let preview = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .map(drop);
    let actual = s.branches().merge_branch(fork, None, None).map(drop);
    for outcome in [preview, actual] {
        assert!(
            matches!(&outcome, Err(__e) if __e.producer_refusal::<Tax>() == Some(Untaxed::ZeroCharge)),
            "{outcome:?}"
        );
    }
    assert!(charges(&s).is_empty());
}
