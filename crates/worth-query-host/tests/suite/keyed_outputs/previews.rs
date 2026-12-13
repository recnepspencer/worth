//! A merged invoice can require rows that neither head holds.

use super::*;
use worth_query_host::{Ability, BranchId, ConflictKind, Resolutions};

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
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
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
    let choices = Resolutions::new();
    let review = s.branches().preview_merge(fork, &choices).unwrap();
    assert_eq!(
        review
            .conflicts()
            .iter()
            .map(|c| c.kind())
            .collect::<Vec<_>>(),
        [ConflictKind::Law]
    );
    assert!(review.landed().is_none());
    let actual = s.branches().merge_branch(fork, &choices, None, None);
    assert!(matches!(actual, Err(Error::Relational(inner))
        if matches!(*inner, worth_relational::Error::Law { law: worth_value::GraphBreach::Uniqueness, .. })));
    assert_eq!(lines(&s), before);
}

#[test]
fn a_new_charge_refused_by_its_reader_blocks_preview_and_merge() {
    let (s, invoice, fork) = divergent();
    change(&s, invoice, Invoice::PRICE, 0).unwrap();
    let choices = Resolutions::new();
    let preview = s.branches().preview_merge(fork, &choices).map(drop);
    let actual = s
        .branches()
        .merge_branch(fork, &choices, None, None)
        .map(drop);
    for outcome in [preview, actual] {
        assert!(
            matches!(&outcome, Err(Error::ProducerRefused { reason }) if reason.contains("zero charge")),
            "{outcome:?}"
        );
    }
    assert!(charges(&s).is_empty());
}
