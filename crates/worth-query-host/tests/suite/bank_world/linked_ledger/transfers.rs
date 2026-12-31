use super::*;

#[test]
fn linked_ledger_survives_a_subject_transfer_and_refuses_cold_competition() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((book, first, invoice), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { year: 2026 })?;
            let invoice = d.insert(Invoice {
                book,
                number: 1,
                cents: 54,
            })?;
            let first = d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
            Ok((book, first, invoice))
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let id = pin.query(Entries).unwrap().rows()[0].id().unwrap();
    let payment = pin.get(id).unwrap().unwrap().payment;
    let back = pin.get(payment).unwrap().unwrap().entry;
    assert_eq!(back, id);
    let vertices = [id.id(), payment.id()];
    let edges = [pin.get(id).unwrap().unwrap().payment.id(), back.id()]
        .map(|to| vertices.iter().position(|&v| v == to).unwrap() as u64);
    assert_eq!(edges.as_slice(), numbers(definition(MODEL, "bindVector")));
    assert!(pin.edge::<Settles>(payment, id).unwrap());
    assert!(pin.edge::<SettledBy>(id, payment).unwrap());
    assert!(pin.edge::<Posted>(id, payment).unwrap());
    let head = pin.commit();
    drop(pin);
    drop(s);
    drop(home);
    let home = open(&disk);
    let s = home.session(who).unwrap();
    let dispute = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(first, Payment::ACTIVE, false)
    });
    assert!(
        matches!(dispute.as_ref().err(), Some(Error::BrokenReference(b)) if b.breach==ReferenceBreach::Withdrawn && b.row=="ledger.entry" && b.field=="payment" && b.subject==invoice.id()),
        "{:?}",
        dispute.err()
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    let duplicate = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(Payment {
            book,
            number: 1,
            active: true,
        })
    });
    assert!(matches!(
        duplicate,
        Err(Error::ContestedKey {
            row: "ledger.settlement",
            ..
        })
    ));
    assert_eq!(s.pin().unwrap().commit(), head);
    let broken = s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(invoice, Invoice::CENTS, 0));
    assert!(
        matches!(broken,Err(Error::BrokenReference(b)) if b.subject==invoice.id() && b.field=="verification.posted" && b.breach==ReferenceBreach::Missing)
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    let missing = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(invoice, Invoice::NUMBER, 2)
    });
    assert!(
        matches!(missing,Err(Error::BrokenReference(b)) if b.breach==ReferenceBreach::Missing && b.subject==invoice.id() && b.field=="payment")
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(first, Payment::ACTIVE, false)?;
        d.insert(Payment {
            book,
            number: 1,
            active: true,
        })
    })
    .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.get(id).unwrap().unwrap().payment, payment);
    assert!(pin.edge::<SettledBy>(id, payment).unwrap());
    assert!(pin.edge::<Posted>(id, payment).unwrap());
    assert!(pin.edge::<Settles>(payment, id).unwrap());
}

#[test]
fn two_dirty_subjects_have_no_race_winner() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let head = s.pin().unwrap().commit();
    let result = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        let book = d.insert(Book { year: 2026 })?;
        d.insert(Invoice {
            book,
            number: 1,
            cents: 54,
        })?;
        for _ in 0..2 {
            d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
        }
        Ok(())
    });
    assert!(matches!(
        result,
        Err(Error::ContestedKey {
            row: "ledger.settlement",
            ..
        })
    ));
    assert_eq!(s.pin().unwrap().commit(), head);
}

#[test]
fn reference_cohort_trace() {
    use std::fmt::Write;
    let home = open(&RamDisk::new());
    let who = principal(&home, "trace", OWNER);
    let session = home.session(who).unwrap();
    let mut recorded = String::from(
        "{\n  \"#meta\": { \"format\": \"ITF\" },\n  \"vars\": [\"trace\"],\n  \"states\": [",
    );
    for (i, op) in ["start", "missing", "pair"].into_iter().enumerate() {
        if i > 0 {
            let result = session.act::<Edit, _>(Run::Fresh, who, None, |d| {
                let book = d.insert(Book { year: 2026 })?;
                d.insert(Invoice {
                    book,
                    number: 1,
                    cents: 54,
                })?;
                if op == "pair" {
                    d.insert(Payment {
                        book,
                        number: 1,
                        active: true,
                    })?;
                }
                Ok(())
            });
            if op == "missing" {
                assert!(matches!(result, Err(Error::BrokenReference(_))));
            } else {
                result.unwrap();
            }
            recorded.push(',');
        }
        let pin = session.pin().unwrap();
        let entries = pin.query(Entries).unwrap();
        let mut visible = entries.rows().len();
        let mut paired = false;
        if let Some(entry) = entries.rows().first() {
            let id = entry.id().unwrap();
            let payment = pin.get(id).unwrap().unwrap().payment;
            if let Some(row) = pin.get(payment).unwrap() {
                visible += 1;
                paired = row.entry == id
                    && pin.edge::<SettledBy>(id, payment).unwrap()
                    && pin.edge::<Settles>(payment, id).unwrap();
            }
        }
        write!(recorded,r##"
    {{ "#meta": {{ "index": {i} }}, "op": "{op}", "visible": {{ "#bigint": "{visible}" }}, "paired": {paired} }}"##).unwrap();
    }
    recorded.push_str("\n  ]\n}\n");
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/relational/reference_cohort.itf.json"
    );
    if std::env::var("WORTH_BLESS_TRACES").as_deref() == Ok("1") {
        std::fs::write(path, &recorded).unwrap();
    }
    assert_eq!(recorded, std::fs::read_to_string(path).unwrap());
}
