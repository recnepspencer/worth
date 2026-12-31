use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::stock_ledger::world::*;
use worth_query_host::{
    Acted, Error, Home, RamDisk, RamMedia, ReferenceBreach, Run, Side, SnapshotRead, MAIN,
};

#[test]
fn withdrawal_against_a_new_posting_refuses_both_merge_directions() {
    let home = open(&RamDisk::new(), config(), &Default::default());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((book, receipt), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(receipt, ReceiptRow::ACTIVE, false)
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    let (issue, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
            branches.review(source).map(drop),
            branches.merge_branch(source, None, None).map(drop),
        ] {
            assert!(
                matches!(&outcome,Err(Error::BrokenReference(b)) if b.subject==issue.id() && b.field=="lot" && b.breach==ReferenceBreach::Withdrawn),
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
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
                s.act::<Edit, _>(Run::Fresh, who, None, |d| {
                    d.insert(Allocation { book, lot })
                })
                .and_then(Acted::executed)
                .unwrap()
                .0,
            );
        }
    }
    assert_ne!(ids[0], ids[1]);
    let review = branches.review(draft).unwrap();
    assert!(review.conflicts().is_empty());
    branches
        .merge_branch(draft, Some(review.digest()), None)
        .unwrap();
    drop((s, home));
    let home = open(&disk, config(), &Default::default());
    let s = home.session(who).unwrap();
    let mut expected = ids[1];
    if let Some(reverse) = back {
        let branches = s.branches();
        branches.switch(draft).unwrap();
        s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(book, Book::YEAR, 2027))
            .unwrap();
        let source = if reverse {
            expected = ids[0];
            MAIN
        } else {
            branches.switch(MAIN).unwrap();
            draft
        };
        let review = branches.review(source).unwrap();
        assert!(review.conflicts().is_empty(), "{review:?}");
        branches
            .merge_branch(source, Some(review.digest()), None)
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
    let home = Home::<Stockroom>::open(RamMedia::new(&RamDisk::new()), config())
        .unwrap()
        .0;
    let who = principal(&home, "manager", OWNER);
    let s = home.session(who).unwrap();
    let ((item, a, b), _) = s
        .act::<Move, _>(Run::Fresh, who, None, |d| {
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
        s.act::<Move, _>(Run::Fresh, who, None, |d| {
            d.set(item, Movement::BIN, Some(bin))
        })
        .unwrap();
    }
    let mut old = branches.review(draft).unwrap();
    assert_eq!(old.edge_conflicts().count(), 0);
    assert_eq!(old.field_conflicts().len(), 1);
    let field = old.field_conflicts()[0].clone();
    old.choose(&field, Side::Source).unwrap();
    branches.switch(draft).unwrap();
    s.act::<Move, _>(Run::Fresh, who, None, |d| {
        let replacement = d.insert(Bin { aisle: 1 })?;
        d.set(item, Movement::BIN, Some(replacement))?;
        d.delete(a)
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    let mut current = branches.review(draft).unwrap();
    assert_eq!(current.carry(&old).unwrap().fields.len(), 1);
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
    let (issue, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(receipt, ReceiptRow::NUMBER, 78)
        })
        .unwrap();
    } else {
        for active in [false, true] {
            s.act::<Edit, _>(Run::Fresh, who, None, |d| {
                d.set(receipt, ReceiptRow::ACTIVE, active)
            })
            .unwrap();
        }
    }
    let pin = s.pin().unwrap();
    let next = pin.query(Lots).unwrap().rows()[0].id().unwrap();
    assert_eq!(original == next, rekey);
    for result in [
        branches.review(draft).map(drop),
        branches.merge_branch(draft, None, None).map(drop),
    ] {
        assert!(
            matches!(&result,Err(Error::BrokenReference(b)) if b.breach==ReferenceBreach::Withdrawn && b.subject==issue.id()),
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| d.insert(Book { year: 2026 }))
        .and_then(Acted::executed)
        .unwrap();
    let mut lots = Vec::new();
    let mut receipts = Vec::new();
    for number in 1..=3 {
        let (receipt, _) = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Allocation { book, lot: lots[0] })
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let draft = branches.create("allocate").unwrap();
    for (branch, lot) in [(draft, lots[1]), (MAIN, lots[2])] {
        branches.switch(branch).unwrap();
        s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(item, Allocation::LOT, lot))
            .unwrap();
    }
    let mut old = branches.review(draft).unwrap();
    assert_eq!(old.field_conflicts().len(), 1);
    assert_eq!(old.edge_conflicts().count(), 0);
    let field = old.field_conflicts()[0].clone();
    old.choose(&field, Side::Source).unwrap();
    assert!(branches
        .review(draft)
        .unwrap()
        .carry(&old)
        .unwrap()
        .fields
        .is_empty());
    branches.switch(draft).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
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
    let mut current = branches.review(draft).unwrap();
    assert_eq!(current.carry(&old).unwrap().fields.len(), 1);
}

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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(receipt, ReceiptRow::ACTIVE, active)
        })
        .unwrap();
    }
    branches
        .switch(if on_source { MAIN } else { draft })
        .unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(other, Book::YEAR, 2021))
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
    let review = branches.review(draft).unwrap();
    assert!(review.conflicts().is_empty());
    assert!(review.landed_edges().unwrap().is_empty());
    if hidden {
        assert_eq!(review.landed().unwrap().len(), 1);
    }
    branches
        .merge_branch(draft, Some(review.digest()), None)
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(receipt, ReceiptRow::ACTIVE, active)
        })
        .unwrap();
    }
    branches.switch(draft).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(book, Book::YEAR, 2027))
        .unwrap();
    let lot = s.pin().unwrap().query(Lots).unwrap().rows()[0]
        .id()
        .unwrap();
    branches.switch(MAIN).unwrap();
    branches.merge_branch(draft, None, None).unwrap();
    let head = s.pin().unwrap().commit();
    branches.switch(draft).unwrap();
    let (assignment, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Allocation { book, lot })
        })
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(MAIN).unwrap();
    for result in [
        branches.review(draft).map(drop),
        branches.merge_branch(draft, None, None).map(drop),
    ] {
        assert!(
            matches!(&result,Err(Error::BrokenReference(b)) if b.subject==assignment.id() && b.breach==ReferenceBreach::Withdrawn),
            "{result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), head);
    }
}

#[test]
fn cherry_pick_finds_the_correspondence_in_the_target_history() {
    sync_postings(Births::Direct, SyncRoute::Pick);
}

#[test]
fn a_merge_through_integration_preserves_the_accepted_lot() {
    sync_postings(Births::Inherited, SyncRoute::IntoMain);
}

#[test]
fn a_back_merge_through_integration_preserves_the_development_lot() {
    sync_postings(Births::Inherited, SyncRoute::IntoDev);
}

#[test]
fn a_replacement_lot_does_not_inherit_an_accepted_correspondence() {
    sync_postings(Births::Direct, SyncRoute::Replace);
}

#[test]
fn cherry_pick_finds_the_correspondence_in_the_picked_history() {
    sync_postings(Births::BackMerge, SyncRoute::Pick);
}

#[test]
fn independent_lots_correspond_through_an_intermediate_birth() {
    sync_postings(Births::Independent, SyncRoute::IntoMain);
}

#[test]
fn a_back_merge_follows_both_accepted_births() {
    sync_postings(Births::Independent, SyncRoute::IntoDev);
}

#[test]
fn two_branches_can_reach_the_same_third_lot_without_reaching_each_other() {
    sync_postings(Births::Common, SyncRoute::IntoMain);
}

#[test]
fn a_fourth_lot_cannot_reuse_the_three_branches_correspondence() {
    sync_postings(Births::Independent, SyncRoute::Replace);
}

enum Births {
    Direct,
    BackMerge,
    Inherited,
    Independent,
    Common,
}

enum SyncRoute {
    Pick,
    IntoMain,
    IntoDev,
    Replace,
}

fn sync_postings(births: Births, route: SyncRoute) {
    let home = open(&RamDisk::new(), config(), &Default::default());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((book, receipt), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
    let dev = branches.create("dev").unwrap();
    branches.switch(MAIN).unwrap();
    let accepting = match births {
        Births::Inherited | Births::Independent | Births::Common => {
            branches.create("integration").unwrap()
        }
        Births::Direct | Births::BackMerge => MAIN,
    };
    let lot = || {
        s.pin().unwrap().query(Lots).unwrap().rows()[0]
            .id()
            .unwrap()
    };
    let post = || {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Issue {
                book,
                number: 7,
                count: 1,
                bound: true,
            })
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
    };
    let activate = |branch| {
        branches.switch(branch).unwrap();
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(receipt, ReceiptRow::ACTIVE, true)
        })
        .unwrap();
        lot()
    };
    let original = activate(dev);
    let (first, intermediate, accepted) = if matches!(births, Births::BackMerge) {
        let main = activate(MAIN);
        assert_ne!(original, main);
        let first = post();
        branches.switch(dev).unwrap();
        branches.merge_branch(MAIN, None, None).unwrap();
        assert_eq!(lot(), original);
        (first, main, main)
    } else {
        let first = post();
        let retained = activate(accepting);
        assert_ne!(original, retained);
        if matches!(births, Births::Common) {
            // Both tips will have accepted integration independently.
            branches.switch(dev).unwrap();
            branches.merge_branch(accepting, None, None).unwrap();
            assert_eq!(lot(), original);
        } else {
            branches.merge_branch(dev, None, None).unwrap();
            assert_eq!(lot(), retained);
        }
        let mut main = retained;
        if accepting != MAIN {
            branches.switch(MAIN).unwrap();
            // Force a real merge even when MAIN inherits the integration lot.
            s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(book, Book::YEAR, 2027))
                .unwrap();
            assert!(s.pin().unwrap().query(Lots).unwrap().rows().is_empty());
            if matches!(births, Births::Independent | Births::Common) {
                main = activate(MAIN);
                assert_ne!(main, original);
                assert_ne!(main, retained);
            }
            branches.merge_branch(accepting, None, None).unwrap();
            assert_eq!(lot(), main);
        }
        (first, retained, main)
    };
    if matches!(route, SyncRoute::Replace) {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.delete(first)?;
            d.set(receipt, ReceiptRow::ACTIVE, false)
        })
        .unwrap();
        let replacement = activate(MAIN);
        assert_ne!(replacement, intermediate);
        assert_ne!(replacement, accepted);
        assert_ne!(replacement, original);
    }
    branches.switch(dev).unwrap();
    let second = post();
    let change = s.pin().unwrap().commit();
    let expected = if matches!(route, SyncRoute::IntoDev) {
        original
    } else {
        branches.switch(MAIN).unwrap();
        accepted
    };
    match route {
        SyncRoute::Pick => {
            let head = s.pin().unwrap().commit();
            branches.cherry_pick(change).unwrap();
            let info = s.commit_info(s.pin().unwrap().commit()).unwrap().unwrap();
            assert_eq!(info.parents(), &[head]);
            assert_eq!(info.replayed_from(), Some(change));
        }
        SyncRoute::IntoMain | SyncRoute::IntoDev => {
            let source = if matches!(route, SyncRoute::IntoDev) {
                MAIN
            } else {
                dev
            };
            let review = branches.review(source).unwrap();
            assert!(review.conflicts().is_empty());
            branches
                .merge_branch(source, Some(review.digest()), None)
                .unwrap();
            assert_eq!(s.pin().unwrap().row(book).unwrap().year, 2027);
        }
        SyncRoute::Replace => {
            let head = s.pin().unwrap().commit();
            for outcome in [
                branches.review(dev).map(drop),
                branches.merge_branch(dev, None, None).map(drop),
            ] {
                assert!(
                    matches!(&outcome, Err(Error::BrokenReference(b)) if b.subject == second.id() && b.breach == ReferenceBreach::Withdrawn),
                    "{outcome:?}"
                );
                assert_eq!(s.pin().unwrap().commit(), head);
            }
            return;
        }
    }
    let pin = s.pin().unwrap();
    assert_eq!(lot(), expected);
    let posts = pin.query(Postings).unwrap();
    assert_eq!(posts.rows().len(), 2);
    for posting in posts.rows() {
        let id = posting.id().unwrap();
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
}

#[test]
fn a_common_partner_cannot_hide_withdrawal_in_review() {
    withdrawn_lot(Attempt::Review);
}

#[test]
fn a_common_partner_cannot_hide_withdrawal_at_landing() {
    withdrawn_lot(Attempt::Merge);
}

#[test]
fn a_common_partner_cannot_hide_withdrawal_on_the_source() {
    withdrawn_lot(Attempt::Reverse);
}

#[test]
fn a_common_partner_cannot_hide_withdrawal_on_a_pick() {
    withdrawn_lot(Attempt::Pick);
}

#[test]
fn keeping_a_lot_against_withdrawal_does_not_make_it_a_new_birth() {
    withdrawn_lot(Attempt::Keep);
}

#[test]
fn a_partner_cannot_reconnect_a_kept_lot_during_review() {
    withdrawn_lot(Attempt::KeepReview);
}

#[test]
fn a_partner_cannot_reconnect_a_kept_lot_at_landing() {
    withdrawn_lot(Attempt::KeepMerge);
}

#[test]
fn a_partner_cannot_reconnect_a_kept_lot_in_reverse() {
    withdrawn_lot(Attempt::KeepReverse);
}

#[test]
fn a_partner_that_merged_a_kept_lot_cannot_bridge_its_replacement() {
    withdrawn_lot(Attempt::ViaPartner);
}

enum Attempt {
    KeepReview,
    KeepMerge,
    KeepReverse,
    ViaPartner,
    Review,
    Merge,
    Reverse,
    Pick,
    Keep,
}

fn withdrawn_lot(attempt: Attempt) {
    let home = open(&RamDisk::new(), config(), &Default::default());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((book, receipt), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
    let head = || s.pin().unwrap().commit();
    let lot = || {
        s.pin().unwrap().query(Lots).unwrap().rows()[0]
            .id()
            .unwrap()
    };
    let active = |value| {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(receipt, ReceiptRow::ACTIVE, value)
        })
        .unwrap();
    };
    let partner = if matches!(attempt, Attempt::Keep) {
        None
    } else {
        let dev = branches.create("dev").unwrap();
        branches.switch(dev).unwrap();
        active(true);
        Some((dev, head(), lot()))
    };
    branches.switch(MAIN).unwrap();
    active(true);
    let (fork, old) = (head(), lot());
    let hotfix = branches.create("hotfix").unwrap();
    branches.switch(MAIN).unwrap();
    let replacement = if let Some((dev, birth, other)) = partner
        && matches!(
            attempt,
            Attempt::Merge | Attempt::Review | Attempt::Reverse | Attempt::Pick
        ) {
        active(false);
        assert!(s.pin().unwrap().query(Lots).unwrap().rows().is_empty());
        active(true);
        let new = lot();
        assert_ne!(old, other);
        assert_ne!(new, other);
        branches.merge_branch(dev, None, None).unwrap();
        assert_eq!(lot(), new);
        branches.switch(hotfix).unwrap();
        branches.merge_branch(dev, None, None).unwrap();
        let mut expected = [fork, birth];
        expected.sort();
        assert_eq!(branches.divergence(MAIN).unwrap().bases, expected);
        new
    } else {
        // Use competing numbers to force a manual choice. Transfer key 7
        // between receipts on the same book to retain its exact holder.
        let number = |n| {
            s.act::<Edit, _>(Run::Fresh, who, None, |d| {
                d.set(receipt, ReceiptRow::NUMBER, n)
            })
            .unwrap();
        };
        number(8);
        let withdrawn = head();
        assert!(!s.pin().unwrap().exists(old).unwrap());
        branches.switch(hotfix).unwrap();
        keep_lot(&s, who, book, receipt);
        assert_eq!(lot(), old);
        branches.switch(MAIN).unwrap();
        number(7);
        let new = lot();
        branches.switch(hotfix).unwrap();
        assert_eq!(branches.divergence(MAIN).unwrap().bases, [withdrawn]);
        if let Some((dev, birth, other)) = partner {
            assert_ne!(other, old);
            assert_ne!(other, new);
            if matches!(attempt, Attempt::ViaPartner) {
                branches.switch(dev).unwrap();
                branches.merge_branch(hotfix, None, None).unwrap();
                assert_eq!(branches.divergence(MAIN).unwrap().bases, [withdrawn]);
            } else {
                branches.merge_branch(dev, None, None).unwrap();
                branches.switch(MAIN).unwrap();
                branches.merge_branch(dev, None, None).unwrap();
                assert_eq!(lot(), new);
                branches.switch(hotfix).unwrap();
                let mut expected = [withdrawn, birth];
                expected.sort();
                assert_eq!(branches.divergence(MAIN).unwrap().bases, expected);
            }
        }
        new
    };
    assert_ne!(old, replacement);
    let (source, holder) = if matches!(attempt, Attempt::ViaPartner) {
        let (dev, _, other) = partner.unwrap();
        (dev, other)
    } else {
        (hotfix, old)
    };
    assert_eq!(lot(), holder);
    let (issue, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Issue {
                book,
                number: 7,
                count: 1,
                bound: true,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let change = head();
    let posting = s.pin().unwrap().query(Postings).unwrap().rows()[0]
        .id()
        .unwrap();
    assert_eq!(s.pin().unwrap().row(posting).unwrap().lot, Some(holder));
    let reverse = matches!(attempt, Attempt::Reverse | Attempt::KeepReverse);
    if !reverse {
        branches.switch(MAIN).unwrap();
    }
    let before = head();
    let result = match attempt {
        Attempt::KeepReview | Attempt::Review => branches.review(source).map(drop),
        Attempt::Merge | Attempt::Keep | Attempt::KeepMerge | Attempt::ViaPartner => {
            branches.merge_branch(source, None, None).map(drop)
        }
        Attempt::KeepReverse | Attempt::Reverse => {
            branches.merge_branch(MAIN, None, None).map(drop)
        }
        Attempt::Pick => branches.cherry_pick(change).map(drop),
    };
    assert!(
        matches!(&result, Err(Error::BrokenReference(b)) if b.subject == issue.id() && b.breach == ReferenceBreach::Withdrawn),
        "{result:?}"
    );
    assert_eq!(head(), before);
    assert_eq!(lot(), if reverse { old } else { replacement });
}

// Move key 7 to another receipt and back while choosing against MAIN's
// change to number 8. The key stays continuously occupied on this branch.
fn keep_lot(
    s: &worth_query_host::Session<Ledger>,
    who: worth_query_decl::EntityId,
    book: worth_query_decl::EntityRef<Book>,
    receipt: worth_query_decl::EntityRef<ReceiptRow>,
) {
    let branches = s.branches();
    let old = s.pin().unwrap().query(Lots).unwrap().rows()[0]
        .id()
        .unwrap();
    let (alternate, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(receipt, ReceiptRow::NUMBER, 9)?;
            d.insert(ReceiptRow {
                book,
                number: 7,
                active: true,
            })
        })
        .and_then(Acted::executed)
        .unwrap();

    assert!(s.pin().unwrap().exists(old).unwrap());
    let mut choices = branches.review(MAIN).unwrap();
    let field = choices.field_conflicts()[0].clone();
    assert_eq!(field.is(ReceiptRow::NUMBER), Some(receipt));
    choices.choose(&field, Side::Target).unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(choices, None)
        .unwrap();
    assert_eq!(s.pin().unwrap().row(receipt).unwrap().number, 9);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.delete(alternate)?;
        d.set(receipt, ReceiptRow::NUMBER, 7)
    })
    .unwrap();

    assert!(s.pin().unwrap().exists(old).unwrap());
}

mod depth;
