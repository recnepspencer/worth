use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    MoveBirth,
    RenewBirth,
    SameKey,
    OmitBirth,
    Absorb,
    Merge,
    Split,
    Transfer,
}

fn consume_and_refill(change: Change, order: [u64; 3]) -> Result<(), Error> {
    // A consumes a prior, B refills its address, C supplies the cross-writer
    // prior. On a second edit C takes B's row while A repeats the same plan.
    let refilled = match change {
        Change::Absorb | Change::Merge => 3,
        Change::Split
        | Change::Transfer
        | Change::MoveBirth
        | Change::RenewBirth
        | Change::SameKey
        | Change::OmitBirth => 1,
    };
    let result = if matches!(change, Change::Absorb | Change::SameKey | Change::OmitBirth) {
        1
    } else {
        2
    };
    let (home, _) =
        worth_query_open::HomeBuilder::<NamedLedger>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<PostInvoice>(move |reads, invoice, rows| {
                let writer = reads.read_field(invoice, Invoice::NUMBER)?;
                let step = reads.read_field(invoice, Invoice::CENTS)?;
                let mut emit = |key, plan| {
                    let payment = rows.target::<Settlement>(Number(7))?.into();
                    let entry = rows.put(
                        Number(key),
                        NewEntry {
                            cents: key,
                            payment,
                        },
                    )?;
                    if let Some(plan) = plan {
                        rows.name(entry, plan)
                    } else {
                        Ok(())
                    }
                };
                let birth = |n| {
                    Some(if change == Change::RenewBirth {
                        NamePlan::renewable_birth::<Names>(&Number(n))
                    } else {
                        NamePlan::birth::<Names>(&Number(n))
                    })
                };
                match (writer, step) {
                    (1, 0) if change != Change::Transfer => {
                        emit(1, birth(1))?;
                        if refilled == 3 {
                            emit(3, birth(3))?;
                        }
                    }
                    (3, 0) if change == Change::Transfer => emit(1, birth(1))?,
                    (2, 0) => emit(5, None)?,
                    (2, 1) if matches!(change, Change::SameKey | Change::OmitBirth) => {
                        emit(1, birth(1))?
                    }
                    (3, 2) if change == Change::SameKey => emit(1, birth(1))?,
                    (2, 1) | (3, 2) => emit(refilled, None)?,
                    (1, 1 | 2) => match change {
                        Change::Absorb => {
                            emit(1, Some(NamePlan::merge_keeping(Number(1), &[Number(3)])))?
                        }
                        Change::Merge => emit(2, Some(NamePlan::merge(&[Number(1), Number(3)])))?,
                        Change::Split => {
                            for key in [2, 4] {
                                emit(
                                    key,
                                    Some(NamePlan::split::<Names, _>(
                                        Number(1),
                                        Role::Entry,
                                        Side { key },
                                    )),
                                )?;
                            }
                        }
                        Change::SameKey | Change::OmitBirth => {}
                        Change::MoveBirth | Change::RenewBirth => emit(2, birth(1))?,
                        Change::Transfer => emit(2, Some(NamePlan::merge_keeping(Number(1), &[])))?,
                    },
                    _ => {}
                }
                Ok(step)
            })
            .bind_row_producer::<PostPayment>(|reads, payment, rows| {
                let key = reads.read_field(payment, Payment::NUMBER)?;
                let entry = rows.target::<Entry>(Number(key))?.into();
                rows.put(Number(7), NewSettlement { entry })?;
                Ok(key)
            })
            .open()
            .unwrap();
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who)?;
    let ((writers, payment), _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let book = d.insert(Book { year: 2026 })?;
            let mut writers = Vec::new();
            for number in order {
                writers.push(d.insert(Invoice {
                    book,
                    number,
                    cents: 0,
                })?);
            }
            let payment = d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
            Ok((writers, payment))
        })
        .and_then(Acted::executed)?;
    let entries = || {
        let view = s.pin().unwrap();
        view.query(Entries)
            .unwrap()
            .rows()
            .iter()
            .map(|row| {
                let id = row.id().unwrap();
                (view.row(id).unwrap().cents, id)
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let opening = entries();
    let name = s.pin()?.name_of(opening[&1].id())?.unwrap();
    let advance = |step| {
        s.act(Run::fresh(who, Edit {}), |d, _| {
            for &writer in &writers {
                d.set(writer, Invoice::CENTS, step)?;
            }
            d.set(payment, Payment::NUMBER, result)
        })
        .and_then(Acted::executed)
    };
    advance(1)?;
    let current = entries();
    let arrival = current[&refilled];
    let after = s.pin()?;
    if !matches!(change, Change::SameKey | Change::OmitBirth) {
        assert!(!opening.values().any(|&id| id == arrival));
        assert_eq!(after.name_of(arrival.id())?, None);
    }
    assert_eq!(
        after.row(after.row(arrival)?.payment)?.entry,
        current[&result]
    );
    let kept = after.name_of(current[&result].id())?.unwrap();
    match change {
        Change::Absorb => {
            assert_eq!(opening[&1], current[&1]);
            assert_eq!(name, kept);
        }
        Change::SameKey | Change::OmitBirth => {
            assert_eq!(name, kept);
            assert_eq!(opening[&1], arrival);
        }
        Change::MoveBirth => {
            assert_eq!(name, kept);
            assert_ne!(opening[&1], current[&2]);
        }
        Change::RenewBirth => {
            assert_eq!(name, kept);
            assert_eq!(opening[&1], current[&2]);
        }
        Change::Transfer => assert_eq!(name, kept),
        Change::Merge => assert_ne!(name, kept),
        Change::Split => {
            assert_ne!(name, kept);
            assert_ne!(after.name_of(current[&4].id())?.unwrap(), kept);
        }
    }
    if change == Change::OmitBirth {
        // The unchanged settlement still pins the named entry. A sibling
        // that only repeats its address cannot redirect that reference.
        assert!(matches!(
            advance(2),
            Err(ref __e) if __e.code() == "REL_BROKEN_REFERENCE"
        ));
        assert_eq!(s.pin()?.commit(), after.commit());
        assert_eq!(entries(), current);
        return Ok(());
    }
    advance(2)?;
    assert_eq!(
        entries(),
        current,
        "a settled plan must allow ordinary handoff"
    );
    Ok(())
}

fn check_refills(change: Change) {
    let cases = [
        [1, 2, 3],
        [3, 2, 1],
        [2, 1, 3],
        [3, 1, 2],
        [1, 3, 2],
        [2, 3, 1],
    ]
    .map(|order| (order, consume_and_refill(change, order)));
    assert!(cases.iter().all(|(_, r)| r.is_ok()), "{cases:?}");
}

#[test]
fn a_sibling_can_refill_an_absorbed_key() {
    check_refills(Change::Absorb);
}

#[test]
fn a_sibling_can_refill_a_merge_parent() {
    check_refills(Change::Merge);
}

#[test]
fn a_sibling_can_refill_a_split_parent() {
    check_refills(Change::Split);
}

#[test]
fn a_sibling_can_refill_a_keeper_supplied_by_another_writer() {
    check_refills(Change::Transfer);
}

#[test]
fn a_sibling_can_refill_the_old_key_of_a_moved_birth() {
    check_refills(Change::MoveBirth);
}

#[test]
fn a_sibling_can_refill_the_old_key_of_a_moved_renewable_birth() {
    check_refills(Change::RenewBirth);
}

#[test]
fn a_sibling_repeating_the_same_birth_at_the_same_key_keeps_the_holder() {
    check_refills(Change::SameKey);
}

#[test]
fn an_unnamed_sibling_cannot_redirect_a_posted_reference() {
    check_refills(Change::OmitBirth);
}
