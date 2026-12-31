use super::*;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

#[test]
fn a_branch_dispute_cannot_silently_detach_a_posted_invoice() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops([
            LedgerOp::InsertBook { year: 2026 },
            LedgerOp::InsertInvoiceOnLastBook {
                number: 2,
                cents: 54,
            },
            LedgerOp::InsertPaymentOnLastBook {
                number: 2,
                active: true,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (book, invoice, payment) = (seeded.books[0], seeded.invoices[0], seeded.payments[0]);
    let branches = s.branches();
    let dispute = branches.create("dispute").unwrap();
    branches.switch(dispute).unwrap();
    s.act(Run::fresh(Edit::ops([
        LedgerOp::DeleteInvoice { invoice },
        LedgerOp::SetPaymentActive {
            payment,
            active: false,
        },
    ])))
    .unwrap();
    branches.switch(worth_query_host::MAIN).unwrap();
    let (_posted, _) = s
        .act(Run::fresh(Edit::ops([
            LedgerOp::InsertPayment {
                book,
                number: 1,
                active: true,
            },
            LedgerOp::InsertInvoice {
                book,
                number: 1,
                cents: 0,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let head = s.pin().unwrap().commit();
    for result in [
        branches
            .review(worth_query_host::ReviewTarget::Merge(dispute))
            .map(drop),
        branches.merge_branch(dispute, None, None).map(drop),
    ] {
        assert!(
            matches!(&result, Err(__e) if __e.code() == "REL_BROKEN_REFERENCE"),
            "{result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), head);
    }
}

#[test]
fn cyclic_settlement_survives_history_moves_and_cold_replay() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops([LedgerOp::InsertBook { year: 2026 }])))
        .and_then(Acted::executed)
        .unwrap();
    let book = seeded.books[0];
    let branches = s.branches();
    let draft = branches.create("post").unwrap();
    let pick = branches.create("pick").unwrap();
    branches.switch(draft).unwrap();
    s.act(Run::fresh(Edit::ops([
        LedgerOp::InsertInvoice {
            book,
            number: 7,
            cents: 54,
        },
        LedgerOp::InsertPayment {
            book,
            number: 7,
            active: true,
        },
    ])))
    .unwrap();
    let pin = s.pin().unwrap();
    let entry = pin.query(Entries).unwrap().rows()[0].id().unwrap();
    let payment = pin.row(entry).unwrap().payment;
    let commit = pin.commit();
    drop(pin);
    let check = |s: &worth_query_host::Session<Ledger>| {
        let p = s.pin().unwrap();
        assert_eq!(p.row(entry).unwrap().payment, payment);
        assert_eq!(p.row(payment).unwrap().entry, entry);
        assert!(p.edge::<Settles>(payment, entry).unwrap());
        assert!(p.edge::<SettledBy>(entry, payment).unwrap());
        assert!(p.edge::<Posted>(entry, payment).unwrap());
    };
    branches.switch(pick).unwrap();
    branches.cherry_pick(commit).unwrap();
    check(&s);
    let landed = s.pin().unwrap().commit();
    branches.revert_commit(landed).unwrap();
    assert!(s.pin().unwrap().query(Entries).unwrap().rows().is_empty());
    branches.switch(worth_query_host::MAIN).unwrap();
    assert!(branches
        .review(worth_query_host::ReviewTarget::Merge(draft))
        .unwrap()
        .fast_forward());
    branches.merge_branch(draft, None, None).unwrap();
    check(&s);
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert!(s.pin().unwrap().query(Entries).unwrap().rows().is_empty());
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    check(&s);
    drop((s, home));
    let home = open(&disk);
    check(&home.session(who).unwrap());
}
