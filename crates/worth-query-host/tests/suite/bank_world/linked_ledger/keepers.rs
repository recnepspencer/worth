use super::*;

fn named_ledger(mutual: bool) -> Home<NamedLedger> {
    Home::<NamedLedger>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<PostInvoice>(move |reads, invoice, rows| {
            let origin = reads.field(invoice, Invoice::CENTS)?;
            let key = reads.field(invoice, Invoice::NUMBER)?;
            let payment = rows.target::<Settlement>(Number(origin))?.into();
            let entry = rows.put(
                Number(key),
                NewEntry {
                    cents: origin,
                    payment,
                },
            )?;
            if origin == 1 || mutual {
                let plan = if origin == key {
                    NamePlan::birth::<Names>(&Number(origin))
                } else {
                    NamePlan::merge_keeping(Number(origin), &[])
                };
                rows.name(entry, plan)?;
            }
            if mutual && key != origin {
                let payment = rows.target::<Settlement>(Number(origin))?.into();
                rows.put(
                    Number(4 - origin),
                    NewEntry {
                        cents: origin + 10,
                        payment,
                    },
                )?;
            }
            Ok(key)
        })
        .produce_rows::<PostPayment>(|reads, payment, rows| {
            let key = reads.field(payment, Payment::NUMBER)?;
            let origin = if reads.field(payment, Payment::ACTIVE)? {
                1
            } else {
                3
            };
            let entry = rows.target::<Entry>(Number(key))?.into();
            rows.put(Number(origin), NewSettlement { entry })?;
            Ok(key)
        })
        .open()
        .unwrap()
        .0
}

#[test]
fn a_keeper_moves_between_keys_without_moving_its_cyclic_references() {
    let home = named_ledger(false);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((invoice, payment), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { year: 2026 })?;
            let invoice = d.insert(Invoice {
                book,
                number: 1,
                cents: 1,
            })?;
            let payment = d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
            Ok((invoice, payment))
        })
        .and_then(Acted::executed)
        .unwrap();
    let before = s.pin().unwrap();
    let id = before.query(Entries).unwrap().rows()[0].id().unwrap();
    let name = before.name_of(id.id()).unwrap().unwrap();
    let settlement = before.row(id).unwrap().payment;
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(invoice, Invoice::NUMBER, 2)?;
        d.set(payment, Payment::NUMBER, 2)
    })
    .and_then(Acted::executed)
    .unwrap();
    let after = s.pin().unwrap();
    assert_eq!(after.query(Entries).unwrap().rows()[0].id().unwrap(), id);
    assert_eq!(after.name_of(id.id()).unwrap(), Some(name));
    assert_eq!(after.row(settlement).unwrap().entry, id);
    assert!(after.edge::<SettledBy>(id, settlement).unwrap());
    let stale = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(payment, Payment::NUMBER, 1)
    });
    assert!(
        matches!(stale, Err(Error::BrokenReference(b)) if b.breach == ReferenceBreach::Missing)
    );
    assert_eq!(s.pin().unwrap().commit(), after.commit());
}

fn rename_and_refill(mutual: bool, allocation: [u64; 2]) -> (bool, Result<(), Error>) {
    let home = named_ledger(mutual);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (mut pairs, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { year: 2026 })?;
            let mut pairs = Vec::new();
            for number in allocation {
                let invoice = d.insert(Invoice {
                    book,
                    number,
                    cents: number,
                })?;
                let payment = d.insert(Payment {
                    book,
                    number,
                    active: number == 1,
                })?;
                pairs.push((number, invoice, payment));
            }
            Ok(pairs)
        })
        .and_then(Acted::executed)
        .unwrap();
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
    let moved = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            for &(number, invoice, payment) in &pairs {
                let target = if number == 1 || mutual { number + 1 } else { 1 };
                d.set(invoice, Invoice::NUMBER, target)?;
                d.set(payment, Payment::NUMBER, target)?;
            }
            Ok(())
        })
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
