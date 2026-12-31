use super::*;
use worth_query_ops::OpsReadExt;

#[test]
fn a_keeper_moves_between_keys_without_moving_its_cyclic_references() {
    let home = named_ledger(false);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops([
            LedgerOp::InsertBook { year: 2026 },
            LedgerOp::InsertInvoiceOnLastBook {
                number: 1,
                cents: 1,
            },
            LedgerOp::InsertPaymentOnLastBook {
                number: 1,
                active: true,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (invoice, payment) = (seeded.invoices[0], seeded.payments[0]);
    let before = s.pin().unwrap();
    let id = before.query(Entries).unwrap().rows()[0].id().unwrap();
    let name = before.name_of(id.id()).unwrap().unwrap();
    let settlement = before.row(id).unwrap().payment;
    s.act(Run::fresh(Edit::ops([
        LedgerOp::SetInvoiceNumber { invoice, number: 2 },
        LedgerOp::SetPaymentNumber { payment, number: 2 },
    ])))
    .and_then(Acted::executed)
    .unwrap();
    let after = s.pin().unwrap();
    assert_eq!(after.query(Entries).unwrap().rows()[0].id().unwrap(), id);
    assert_eq!(after.name_of(id.id()).unwrap(), Some(name));
    assert_eq!(after.row(settlement).unwrap().entry, id);
    assert!(after.edge::<SettledBy>(id, settlement).unwrap());
    let stale = s.act(Run::fresh(Edit::ops([LedgerOp::SetPaymentNumber {
        payment,
        number: 1,
    }])));
    assert!(matches!(stale, Err(ref __e) if __e.code() == "REL_BROKEN_REFERENCE"));
    assert_eq!(s.pin().unwrap().commit(), after.commit());
}

fn rename_and_refill(mutual: bool, allocation: [u64; 2]) -> (bool, Result<(), Error>) {
    let home = named_ledger(mutual);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let mut ops = vec![LedgerOp::InsertBook { year: 2026 }];
    for number in allocation {
        ops.push(LedgerOp::InsertInvoiceOnLastBook {
            number,
            cents: number,
        });
        ops.push(LedgerOp::InsertPaymentOnLastBook {
            number,
            active: number == 1,
        });
    }
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops(ops)))
        .and_then(Acted::executed)
        .unwrap();
    let mut pairs: Vec<_> = allocation
        .into_iter()
        .zip(seeded.invoices.into_iter().zip(seeded.payments))
        .map(|(n, (i, p))| (n, i, p))
        .collect();
    pairs.sort_by_key(|p| p.0);
    let sibling_first = pairs[1].1.id() < pairs[0].1.id();
    let before = s.pin().unwrap();
    let old: Vec<_> = before
        .query(Entries)
        .unwrap()
        .rows()
        .iter()
        .map(|r| r.id().unwrap())
        .collect();
    assert_eq!(old.len(), 2);
    let mut move_ops = Vec::new();
    for &(number, invoice, payment) in &pairs {
        let target = if number == 1 || mutual { number + 1 } else { 1 };
        move_ops.push(LedgerOp::SetInvoiceNumber {
            invoice,
            number: target,
        });
        move_ops.push(LedgerOp::SetPaymentNumber {
            payment,
            number: target,
        });
    }
    let moved = s
        .act(Run::fresh(Edit::ops(move_ops)))
        .and_then(Acted::executed);
    if let Err(error) = moved {
        return (sibling_first, Err(error));
    }
    let after = s.pin().unwrap();
    let current: Vec<_> = after
        .query(Entries)
        .unwrap()
        .rows()
        .iter()
        .map(|r| r.id().unwrap())
        .collect();
    assert_eq!(current.len(), if mutual { 4 } else { 2 });
    for (i, &id) in old.iter().enumerate() {
        let settlement = before.row(id).unwrap().payment;
        assert_eq!(after.row(settlement).unwrap().entry, current[i]);
        assert!(after.edge::<SettledBy>(current[i], settlement).unwrap());
        if i == 0 || mutual {
            assert_eq!(current[i], id);
            let name = before.name_of(id.id()).unwrap().unwrap();
            assert_eq!(after.name_of(id.id()).unwrap(), Some(name));
        }
    }
    for &arrival in &current[if mutual { 2 } else { 1 }..] {
        assert!(!old.contains(&arrival));
        assert_eq!(after.name_of(arrival.id()).unwrap(), None);
    }
    (sibling_first, Ok(()))
}

fn check_both_orders(mutual: bool) {
    // Slot allocation is permuted. Check the actual materialization order.
    let mut cases = [[1, 3], [3, 1]].map(|allocation| rename_and_refill(mutual, allocation));
    cases.sort_by_key(|&(sibling_first, _)| sibling_first);
    assert!(
        matches!(cases, [(false, Ok(())), (true, Ok(()))]),
        "{cases:?}"
    );
}

#[test]
fn a_sibling_cannot_take_the_keeper_of_a_renamed_entry() {
    check_both_orders(false);
}

#[test]
fn two_keepers_can_refill_each_others_vacated_keys() {
    check_both_orders(true);
}
