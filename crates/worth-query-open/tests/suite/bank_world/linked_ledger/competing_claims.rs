use super::*;
use worth_query_ops::OpsReadExt;

#[test]
fn disclosure_twins_foreign_keys_are_absent() {
    use crate::suite::fixture::{grant, Held, Seen, EDITED_ELSEWHERE};
    use worth_query_host::{GrantTarget, Pace};
    let world = |hidden_number| {
        let disk = RamDisk::new();
        let home = open(&disk);
        let admin = principal(&home, "admin", OWNER);
        let who = principal(&home, "reader", OWNER);
        let hidden = EDITED_ELSEWHERE[0];
        grant(&home, ("hidden", admin), OWNER, GrantTarget::Scope(hidden));
        let s = home.session(who).unwrap();
        let mut live = Held::new(s.live(Entries, Pace::immediate()).unwrap());
        assert_eq!(live.poll(), Seen::Rows(0));
        home.session(admin)
            .unwrap()
            .act(Run::fresh(admin, Edit {}), |d, _| {
                d.in_scope(hidden);
                let book = d.insert(Book { year: 2026 })?;
                d.insert(Invoice {
                    book,
                    number: hidden_number,
                    cents: 19,
                })?;
                d.insert(Payment {
                    book,
                    number: hidden_number,
                    active: true,
                })
            })
            .unwrap();
        assert_eq!(live.poll(), Seen::Quiet);
        let head = s.pin().unwrap().commit();
        let attempt = |count| {
            s.act(Run::fresh(who, Edit {}), |d, _| {
                let book = d.insert(Book { year: 2026 })?;
                d.insert(Invoice {
                    book,
                    number: 9,
                    cents: 54,
                })?;
                for _ in 0..count {
                    d.insert(Payment {
                        book,
                        number: 9,
                        active: true,
                    })?;
                }
                Ok(())
            })
        };
        let missing = attempt(0);
        let Some(worth_query_runtime::ErrorInner::BrokenReference(refusal)) =
            missing.as_ref().err().map(worth_query_runtime::error_inner)
        else {
            panic!("missing expected")
        };
        assert_eq!(refusal.breach, ReferenceBreach::Missing);
        assert_eq!(refusal.field, "payment");
        let transcript = format!("{refusal:?}");
        let duplicate = attempt(2);
        assert!(matches!(duplicate, Err(ref e) if e.code() == "REL_CONTESTED_KEY"));
        assert_eq!(s.pin().unwrap().commit(), head);
        assert_eq!(live.poll(), Seen::Quiet);
        let pair = attempt(1);
        let claims = [pair.is_ok(), duplicate.is_ok(), missing.is_ok()];
        assert_eq!(
            claims.as_slice(),
            items(definition(MODEL, "claimsVector"))
                .into_iter()
                .map(|v| v.parse::<bool>().unwrap())
                .collect::<Vec<_>>()
        );
        pair.unwrap();
        assert_eq!(live.poll(), Seen::Rows(1));
        drop(live);
        drop(s);
        drop(home);
        let home = open(&disk);
        let s = home.session(who).unwrap();
        assert_eq!(s.pin().unwrap().query(Entries).unwrap().rows().len(), 1);
        transcript
    };
    assert_eq!(world(9), world(10));
}

#[test]
fn disclosure_twins_choose_the_visible_failure_in_either_order() {
    use crate::suite::fixture::{grant, EDITED_ELSEWHERE, SCOPE};
    use worth_query_host::GrantTarget;
    let world = |order: &[bool]| {
        let disk = RamDisk::new();
        let home = open(&disk);
        let admin = principal(&home, "admin", OWNER);
        let who = principal(&home, "reader", OWNER);
        let hidden = EDITED_ELSEWHERE[0];
        grant(&home, ("hidden", admin), OWNER, GrantTarget::Scope(hidden));
        let ((period, visible), _) = home
            .session(admin)
            .unwrap()
            .act(Run::fresh(admin, Edit {}), |d, _| {
                let period = d.insert(Period { closed: false })?;
                let mut visible = None;
                for &shown in order {
                    d.in_scope(if shown { SCOPE } else { hidden });
                    let book = d.insert(Book { year: 2026 })?;
                    let invoice = d.insert(Invoice {
                        book,
                        number: 9,
                        cents: 54,
                    })?;
                    d.insert(Payment {
                        book,
                        number: 9,
                        active: true,
                    })?;
                    d.relate::<InPeriod>(invoice, period)?;
                    if shown {
                        visible = Some(invoice.id());
                    }
                }
                Ok((period, visible))
            })
            .and_then(Acted::executed)
            .unwrap();
        let s = home.session(who).unwrap();
        let head = s.pin().unwrap().commit();
        let result = s.act(Run::fresh(who, Edit {}), |d, _| {
            d.set(period, Period::CLOSED, true)
        });
        assert_eq!(s.pin().unwrap().commit(), head);
        let error = result.err().unwrap();
        if let Some(_id) = visible {
            assert!(
                matches!(&error, __e if __e.code() == "REL_BROKEN_REFERENCE"),
                "{error:?}"
            );
            3
        } else {
            assert!(
                matches!(error, ref e if e.code() == "HOST_RELEASE_UNAVAILABLE"),
                "{error:?}"
            );
            0
        }
    };
    let model = include_str!(
        "../../../../../../proofs/lean/composition/reference_cohort/CohortDisclosure.lean"
    );
    assert_eq!(
        [
            world(&[false, true]),
            world(&[true, false]),
            world(&[false, false])
        ]
        .as_slice(),
        numbers(definition(model, "disclosureVector"))
    );
}

#[test]
fn four_subjects_exchange_live_claims_in_seeded_wake_orders() {
    let mut expected = None;
    for seed in 0usize..64 {
        let home = with_workers(&RamDisk::new(), [0, 1, 2, 4, 8][seed % 5]);
        let who = principal(&home, "clerk", OWNER);
        let session = home.session(who).unwrap();
        let (pairs, created) = session
            .act(Run::fresh(who, Edit {}), |d, _| {
                let book = d.insert(Book { year: 2026 })?;
                let mut pairs = Vec::new();
                for number in 0..4 {
                    let invoice = d.insert(Invoice {
                        book,
                        number,
                        cents: number + 10,
                    })?;
                    let payment = d.insert(Payment {
                        book,
                        number,
                        active: true,
                    })?;
                    pairs.push((invoice, payment));
                }
                Ok(pairs)
            })
            .and_then(Acted::executed)
            .unwrap();
        let before = session.pin().unwrap();
        let ids: Vec<_> = before
            .query(Entries)
            .unwrap()
            .rows()
            .iter()
            .map(|row| {
                let id = row.id().unwrap();
                (id, before.get_row(id).unwrap().unwrap().payment)
            })
            .collect();
        let mut order = [0usize, 1, 2, 3, 4, 5, 6, 7];
        let mut random = seed as u64;
        for end in (1..order.len()).rev() {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            order.swap(end, (random >> 32) as usize % (end + 1));
        }
        let (_, receipt) = session
            .act(Run::fresh(who, Edit {}), |d, _| {
                for index in order {
                    let (invoice, payment) = pairs[index / 2];
                    let next = ((index / 2 + 1) % 4) as u64;
                    if index.is_multiple_of(2) {
                        d.set(invoice, Invoice::NUMBER, next)?;
                    } else {
                        d.set(payment, Payment::NUMBER, next)?;
                    }
                }
                Ok(())
            })
            .and_then(Acted::executed)
            .unwrap();
        let pin = session.pin().unwrap();
        for (n, &(entry, payment)) in ids.iter().enumerate() {
            let row = pin.get_row(entry).unwrap().unwrap();
            assert_eq!(row.cents, 10 + ((n + 3) % 4) as u64);
            assert_eq!(row.payment, payment);
            assert_eq!(pin.get_row(payment).unwrap().unwrap().entry, entry);
            assert!(pin.edge::<Posted>(entry, payment).unwrap());
            assert!(pin.edge::<Settles>(payment, entry).unwrap());
        }
        let transcript = (created.commit(), receipt.commit(), pin.commit(), ids);
        assert_eq!(
            expected.get_or_insert_with(|| transcript.clone()),
            &transcript,
            "seed {seed}"
        );
    }
}
