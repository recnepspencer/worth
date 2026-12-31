use super::*;

#[test]
fn an_unreferenced_target_rebirth_does_not_block_a_merge() {
    unreferenced_rebirth(false, false);
}

#[test]
fn an_unreferenced_source_rebirth_does_not_block_a_merge() {
    unreferenced_rebirth(true, false);
}

#[test]
fn a_hidden_rebirth_is_absent_from_review() {
    unreferenced_rebirth(false, true);
}

fn unreferenced_rebirth(on_source: bool, hidden: bool) {
    use crate::suite::fixture::VIEWER;
    use worth_query_decl::Rights;
    use worth_query_host::{Grant, GrantTarget};
    let home = open(&RamDisk::new(), config(), &Default::default());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((book, receipt, other), _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let book = d.insert(Book { year: 2026 })?;
            Ok((
                book,
                d.insert(ReceiptRow {
                    book,
                    number: 7,
                    active: true,
                })?,
                d.insert(Book { year: 2020 })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let draft = branches.create("receipt").unwrap();
    branches
        .switch(if on_source { draft } else { MAIN })
        .unwrap();
    for active in [false, true] {
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.set(receipt, ReceiptRow::ACTIVE, active)
        })
        .unwrap();
    }
    branches
        .switch(if on_source { MAIN } else { draft })
        .unwrap();
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(other, Book::YEAR, 2021)
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    let lot = s.pin().unwrap().query(Lots).unwrap().rows()[0]
        .id()
        .unwrap();
    if hidden {
        home.govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(b"book"),
                who,
                Rights::of(VIEWER),
                GrantTarget::Entity(book.id()),
            ))
        })
        .unwrap();
        assert!(!s.pin().unwrap().exists(lot).unwrap());
    }
    use worth_query_ops::OpsReadExt;
    let before = s.pin().unwrap();
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(draft))
        .unwrap();
    assert!(review.conflicts().is_empty());
    let (rows, edges) = review
        .with_candidate(|p| Ok((p.diff_from(&before)?, p.edge_diff_from(&before)?)))
        .unwrap();
    assert!(edges.is_empty());
    if hidden {
        assert_eq!(rows.len(), 1);
    }
    branches
        .merge_branch(draft, Some(review.digest().unwrap()), None)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.row(other).unwrap().year, 2021);
    assert_eq!(pin.exists(lot).unwrap(), !hidden);
}

#[test]
fn ignoring_an_unused_rebirth_never_certifies_a_later_authored_link() {
    let home = open(&RamDisk::new(), config(), &Default::default());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((book, receipt), _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let book = d.insert(Book { year: 2026 })?;
            Ok((
                book,
                d.insert(ReceiptRow {
                    book,
                    number: 7,
                    active: true,
                })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let draft = branches.create("old-lot").unwrap();
    branches.switch(MAIN).unwrap();
    for active in [false, true] {
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.set(receipt, ReceiptRow::ACTIVE, active)
        })
        .unwrap();
    }
    branches.switch(draft).unwrap();
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(book, Book::YEAR, 2027)
    })
    .unwrap();
    let lot = s.pin().unwrap().query(Lots).unwrap().rows()[0]
        .id()
        .unwrap();
    branches.switch(MAIN).unwrap();
    branches.merge_branch(draft, None, None).unwrap();
    let head = s.pin().unwrap().commit();
    branches.switch(draft).unwrap();
    let (_assignment, _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            d.insert(Allocation { book, lot })
        })
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(MAIN).unwrap();
    for result in [
        branches
            .review(worth_query_host::ReviewTarget::Merge(draft))
            .map(drop),
        branches.merge_branch(draft, None, None).map(drop),
    ] {
        assert!(
            matches!(&result, Err(__e) if __e.code() == "REL_BROKEN_REFERENCE"),
            "{result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), head);
    }
}
