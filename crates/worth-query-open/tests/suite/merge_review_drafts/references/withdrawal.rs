use super::*;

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
    let head = || s.pin().unwrap().commit();
    let lot = || {
        s.pin().unwrap().query(Lots).unwrap().rows()[0]
            .id()
            .unwrap()
    };
    let active = |value| {
        s.act(Run::fresh(who, Edit {}), |d, _| {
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
            s.act(Run::fresh(who, Edit {}), |d, _| {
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
        Attempt::KeepReview | Attempt::Review => branches
            .review(worth_query_host::ReviewTarget::Merge(source))
            .map(drop),
        Attempt::Merge | Attempt::Keep | Attempt::KeepMerge | Attempt::ViaPartner => {
            branches.merge_branch(source, None, None).map(drop)
        }
        Attempt::KeepReverse | Attempt::Reverse => {
            branches.merge_branch(MAIN, None, None).map(drop)
        }
        Attempt::Pick => branches.cherry_pick(change).map(drop),
    };
    assert!(
        matches!(&result, Err(__e) if __e.code() == "REL_BROKEN_REFERENCE"),
        "{result:?}"
    );
    assert_eq!(head(), before);
    assert_eq!(lot(), if reverse { old } else { replacement });
}

// Move key 7 to another receipt and back while choosing against MAIN's
// change to number 8. The key stays continuously occupied on this branch.
pub(super) fn keep_lot(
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
        .act(Run::fresh(who, Edit {}), |d, _| {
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
    let mut choices = branches
        .review(worth_query_host::ReviewTarget::Merge(MAIN))
        .unwrap();
    let field = choices.conflicts()[0].clone();
    assert_eq!(field.matches_field(ReceiptRow::NUMBER), Some(receipt));
    choices.resolve(&field, Side::Target).unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(choices, None)
        .unwrap();
    assert_eq!(s.pin().unwrap().row(receipt).unwrap().number, 9);
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.delete(alternate)?;
        d.set(receipt, ReceiptRow::NUMBER, 7)
    })
    .unwrap();

    assert!(s.pin().unwrap().exists(old).unwrap());
}
