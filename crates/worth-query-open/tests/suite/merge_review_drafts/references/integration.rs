use super::*;
use worth_query_ops::{OpsReadExt, OpsSessionExt};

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
        s.act(Run::fresh(who, Edit {}), |d, _| {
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
        s.act(Run::fresh(who, Edit {}), |d, _| {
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
            s.act(Run::fresh(who, Edit {}), |d, _| {
                d.set(book, Book::YEAR, 2027)
            })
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
        s.act(Run::fresh(who, Edit {}), |d, _| {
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
    let _second = post();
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
            let review = branches
                .review(worth_query_host::ReviewTarget::Merge(source))
                .unwrap();
            assert!(review.conflicts().is_empty());
            branches
                .merge_branch(source, Some(review.digest().unwrap()), None)
                .unwrap();
            assert_eq!(s.pin().unwrap().row(book).unwrap().year, 2027);
        }
        SyncRoute::Replace => {
            let head = s.pin().unwrap().commit();
            for outcome in [
                branches
                    .review(worth_query_host::ReviewTarget::Merge(dev))
                    .map(drop),
                branches.merge_branch(dev, None, None).map(drop),
            ] {
                assert!(
                    matches!(&outcome, Err(__e) if __e.code() == "REL_BROKEN_REFERENCE"),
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
