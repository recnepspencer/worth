use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::stock_ledger::world::*;
use worth_query_host::{Acted, Run, Side, SnapshotRead, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsConflictReviewExt;
use worth_query_ops::OpsReadExt;
use worth_query_ops::ReferenceBreach;

#[test]
fn withdrawal_against_a_new_posting_refuses_both_merge_directions() {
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
    let draft = branches.create("cleanup").unwrap();
    branches.switch(draft).unwrap();
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(receipt, ReceiptRow::ACTIVE, false)
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    let (_issue, _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            d.insert(Issue {
                book,
                number: 7,
                count: 1,
                bound: true,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    for (target, source) in [(MAIN, draft), (draft, MAIN)] {
        branches.switch(target).unwrap();
        let head = s.pin().unwrap().commit();
        for outcome in [
            branches
                .review(worth_query_host::ReviewTarget::Merge(source))
                .map(drop),
            branches.merge_branch(source, None, None).map(drop),
        ] {
            assert!(
                matches!(&outcome, Err(__e) if __e.code() == "REL_BROKEN_REFERENCE"),
                "{target:?}: {outcome:?}"
            );
            assert_eq!(s.pin().unwrap().commit(), head);
        }
    }
}

#[test]
fn independent_births_keep_the_target_lot() {
    independent_births(None);
}

#[test]
fn repeated_import_keeps_the_accepted_correspondence() {
    independent_births(Some(false));
}

#[test]
fn back_merge_inverts_the_accepted_correspondence() {
    independent_births(Some(true));
}

fn independent_births(back: Option<bool>) {
    let disk = RamDisk::new();
    let home = open(&disk, config(), &Default::default());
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
                    active: false,
                })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let draft = branches.create("receipt").unwrap();
    let mut ids = Vec::new();
    let mut assigned = None;
    for branch in [draft, MAIN] {
        branches.switch(branch).unwrap();
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.set(receipt, ReceiptRow::ACTIVE, true)?;
            d.insert(Issue {
                book,
                number: 7,
                count: 1,
                bound: true,
            })
        })
        .unwrap();
        let lot = s.pin().unwrap().query(Lots).unwrap().rows()[0]
            .id()
            .unwrap();
        ids.push(lot);
        if branch == draft {
            assigned = Some(
                s.act(Run::fresh(who, Edit {}), |d, _| {
                    d.insert(Allocation { book, lot })
                })
                .and_then(Acted::executed)
                .unwrap()
                .0,
            );
        }
    }
    assert_ne!(ids[0], ids[1]);
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(draft))
        .unwrap();
    assert!(review.conflicts().is_empty());
    branches
        .merge_branch(draft, Some(review.digest().unwrap()), None)
        .unwrap();
    drop((s, home));
    let home = open(&disk, config(), &Default::default());
    let s = home.session(who).unwrap();
    let mut expected = ids[1];
    if let Some(reverse) = back {
        let branches = s.branches();
        branches.switch(draft).unwrap();
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.set(book, Book::YEAR, 2027)
        })
        .unwrap();
        let source = if reverse {
            expected = ids[0];
            MAIN
        } else {
            branches.switch(MAIN).unwrap();
            draft
        };
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        assert!(review.conflicts().is_empty(), "{review:?}");
        branches
            .merge_branch(source, Some(review.digest().unwrap()), None)
            .unwrap();
        assert_eq!(s.pin().unwrap().row(book).unwrap().year, 2027);
    }
    let pin = s.pin().unwrap();
    assert_eq!(pin.query(Lots).unwrap().rows().len(), 1);
    let allocation = assigned.unwrap();
    assert_eq!(pin.row(allocation).unwrap().lot, expected);
    assert!(pin.edge::<Assigned>(allocation, expected).unwrap());
    let posts = pin.query(Postings).unwrap();
    assert_eq!(posts.rows().len(), 2);
    for p in posts.rows() {
        let id = p.id().unwrap();
        assert_eq!(pin.row(id).unwrap().lot, Some(expected));
        assert!(pin.edge::<Debit>(id, expected).unwrap());
    }
    assert_eq!(
        pin.neighbors_in::<Debit>(expected, 3)
            .unwrap()
            .steps()
            .len(),
        2
    );
    if back.is_some() {
        return;
    }
    use crate::suite::lean_vectors::{definition, numbers};
    let accepted = u64::from(pin.row(allocation).unwrap().lot == ids[1]);
    let stale = stale_posting(false);
    let rekey = stale_posting(true);
    assert_eq!(
        [accepted, rekey, stale].as_slice(),
        numbers(definition(
            include_str!("../../../../../proofs/lean/merge_candidate/MergeCandidate.lean"),
            "referenceVector"
        ))
    );
    let withdrawal = numbers(definition(
        include_str!("../../../../../proofs/lean/relational/ReferenceCohort.lean"),
        "withdrawVector",
    ));
    assert_eq!(u64::from(stale == 0), withdrawal[2]);
}

#[test]
fn competing_destinations_reopen_on_replacement() {
    use crate::suite::stock_movement::{Bin, Move, Movement, Stockroom};
    let home =
        worth_query_open::HomeBuilder::<Stockroom>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "manager", OWNER);
    let s = home.session(who).unwrap();
    let ((item, a, b), _) = s
        .act(Run::fresh(who, Move {}), |d, _| {
            Ok((
                d.insert(Movement { bin: None })?,
                d.insert(Bin { aisle: 1 })?,
                d.insert(Bin { aisle: 2 })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let draft = branches.create("move").unwrap();
    for (branch, bin) in [(draft, a), (MAIN, b)] {
        branches.switch(branch).unwrap();
        s.act(Run::fresh(who, Move {}), |d, _| {
            d.set(item, Movement::BIN, Some(bin))
        })
        .unwrap();
    }
    let mut old = branches
        .review(worth_query_host::ReviewTarget::Merge(draft))
        .unwrap();
    assert_eq!(
        old.conflicts()
            .iter()
            .filter(|c| matches!(
                c,
                worth_query_host::Conflict::Relation { .. }
                    | worth_query_host::Conflict::Name { .. }
                    | worth_query_host::Conflict::Unique { .. }
            ))
            .count(),
        0
    );
    assert_eq!(
        old.conflicts()
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
            .count(),
        1
    );
    let field = old.conflicts()[0].clone();
    old.resolve(&field, Side::Source).unwrap();
    branches.switch(draft).unwrap();
    s.act(Run::fresh(who, Move {}), |d, _| {
        let replacement = d.insert(Bin { aisle: 1 })?;
        d.set(item, Movement::BIN, Some(replacement))?;
        d.delete(a)
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    let mut current = branches
        .review(worth_query_host::ReviewTarget::Merge(draft))
        .unwrap();
    assert_eq!(current.carry_merge(&old).unwrap().len(), 1);
}

/// The draft still points at the opening life. In one target it is
/// rekeyed. In the other its address is reassigned to a fresh generation.
fn stale_posting(rekey: bool) -> u64 {
    let disk = RamDisk::new();
    let home = open(&disk, config(), &Default::default());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let number = if rekey { 77 } else { 7 };
    let ((book, receipt), _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let book = d.insert(Book { year: 2026 })?;
            Ok((
                book,
                d.insert(ReceiptRow {
                    book,
                    number,
                    active: true,
                })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let original = s.pin().unwrap().query(Lots).unwrap().rows()[0]
        .id()
        .unwrap();
    let branches = s.branches();
    let draft = branches.create("post").unwrap();
    branches.switch(draft).unwrap();
    let (_issue, _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            d.insert(Issue {
                book,
                number,
                count: 1,
                bound: true,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(MAIN).unwrap();
    if rekey {
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.set(receipt, ReceiptRow::NUMBER, 78)
        })
        .unwrap();
    } else {
        for active in [false, true] {
            s.act(Run::fresh(who, Edit {}), |d, _| {
                d.set(receipt, ReceiptRow::ACTIVE, active)
            })
            .unwrap();
        }
    }
    let pin = s.pin().unwrap();
    let next = pin.query(Lots).unwrap().rows()[0].id().unwrap();
    assert_eq!(original == next, rekey);
    for result in [
        branches
            .review(worth_query_host::ReviewTarget::Merge(draft))
            .map(drop),
        branches.merge_branch(draft, None, None).map(drop),
    ] {
        assert!(
            matches!(&result, Err(__e) if __e.code() == "REL_BROKEN_REFERENCE"),
            "rekey {rekey}: {result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), pin.commit());
    }
    u64::try_from(s.pin().unwrap().query(Postings).unwrap().rows().len()).unwrap()
}

#[test]
fn an_unchanged_allocation_reopens_if_the_selected_lots_origin_moves() {
    let home = open(&RamDisk::new(), config(), &Default::default());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (book, _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            d.insert(Book { year: 2026 })
        })
        .and_then(Acted::executed)
        .unwrap();
    let mut lots = Vec::new();
    let mut receipts = Vec::new();
    for number in 1..=3 {
        let (receipt, _) = s
            .act(Run::fresh(who, Edit {}), |d, _| {
                d.insert(ReceiptRow {
                    book,
                    number,
                    active: true,
                })
            })
            .and_then(Acted::executed)
            .unwrap();
        receipts.push(receipt);
        let table = s.pin().unwrap().query(Lots).unwrap();
        let fresh = table
            .rows()
            .iter()
            .map(|r| r.id().unwrap())
            .find(|id| !lots.contains(id))
            .unwrap();
        lots.push(fresh);
    }
    let (item, _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            d.insert(Allocation { book, lot: lots[0] })
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let draft = branches.create("allocate").unwrap();
    for (branch, lot) in [(draft, lots[1]), (MAIN, lots[2])] {
        branches.switch(branch).unwrap();
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.set(item, Allocation::LOT, lot)
        })
        .unwrap();
    }
    let mut old = branches
        .review(worth_query_host::ReviewTarget::Merge(draft))
        .unwrap();
    assert_eq!(
        old.conflicts()
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
            .count(),
        1
    );
    assert_eq!(
        old.conflicts()
            .iter()
            .filter(|c| matches!(
                c,
                worth_query_host::Conflict::Relation { .. }
                    | worth_query_host::Conflict::Name { .. }
                    | worth_query_host::Conflict::Unique { .. }
            ))
            .count(),
        0
    );
    let field = old.conflicts()[0].clone();
    old.resolve(&field, Side::Source).unwrap();
    assert!(branches
        .review(worth_query_host::ReviewTarget::Merge(draft))
        .unwrap()
        .carry_merge(&old)
        .unwrap()
        .is_empty());
    branches.switch(draft).unwrap();
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(receipts[1], ReceiptRow::ACTIVE, false)?;
        d.insert(ReceiptRow {
            book,
            number: 2,
            active: true,
        })
    })
    .unwrap();
    assert_eq!(s.pin().unwrap().row(item).unwrap().lot, lots[1]);
    branches.switch(MAIN).unwrap();
    let mut current = branches
        .review(worth_query_host::ReviewTarget::Merge(draft))
        .unwrap();
    assert_eq!(current.carry_merge(&old).unwrap().len(), 1);
}

mod depth;
mod withdrawal;

mod integration;
mod rebirth;
