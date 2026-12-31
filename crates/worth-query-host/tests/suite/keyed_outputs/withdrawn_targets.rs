use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::stock_ledger::world::*;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_host::{Acted, Error, RamDisk, ReferenceBreach, Run, SnapshotRead};

#[test]
fn a_clean_debit_or_reservation_blocks_withdrawal_even_after_recovery() {
    for (count, checkpoint) in [(1, false), (2, true), (257, true)] {
        for bound in [true, false] {
            let disk = RamDisk::new();
            let calls = Arc::new(AtomicUsize::new(0));
            let home = open(&disk, config(), &calls);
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
            if checkpoint {
                home.checkpoint().unwrap();
            }
            let (issues, _) = s
                .act::<Edit, _>(Run::Fresh, who, None, |d| {
                    let mut issues = Vec::new();
                    for _ in 0..count {
                        issues.push(d.insert(Issue {
                            book,
                            number: 7,
                            count: 1,
                            bound,
                        })?);
                    }
                    Ok(issues)
                })
                .and_then(Acted::executed)
                .unwrap();
            let head = s.pin().unwrap().commit();
            drop((s, home));
            let home = open(&disk, config(), &calls);
            let s = home.session(who).unwrap();
            let failed = s
                .act::<Edit, _>(Run::Fresh, who, None, |d| {
                    d.set(receipt, ReceiptRow::ACTIVE, false)
                })
                .err()
                .unwrap();
            let subject = issues.iter().map(|x| x.id()).min().unwrap();
            let field = if bound { "lot" } else { "stock.reserved" };
            assert!(
                matches!(&failed,Error::BrokenReference(b) if b.row=="stock.posting" && b.subject==subject && b.field==field && b.breach==ReferenceBreach::Withdrawn),
                "{failed:?}"
            );
            assert_eq!(calls.load(Ordering::SeqCst), count);
            assert_eq!(s.pin().unwrap().commit(), head);
            s.act::<Edit, _>(Run::Fresh, who, None, |d| {
                for issue in &issues {
                    d.delete(*issue)?;
                }
                d.set(receipt, ReceiptRow::ACTIVE, false)
            })
            .unwrap();
            drop((s, home));
            let home = open(&disk, config(), &calls);
            let pin = home.session(who).unwrap().pin().unwrap();
            assert!(pin.query(Postings).unwrap().rows().is_empty());
            assert!(pin.query(Lots).unwrap().rows().is_empty());
        }
    }
}

#[test]
fn renewal_preserves_the_holder_but_requires_an_explicit_new_request() {
    use crate::suite::lean_vectors::{definition, numbers};
    let vector = numbers(definition(
        include_str!("../../../../../proofs/lean/relational/ReferenceCohort.lean"),
        "withdrawVector",
    ));
    for bound in [true, false] {
        let disk = RamDisk::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let home = open(&disk, config(), &calls);
        let who = principal(&home, "clerk", OWNER);
        let s = home.session(who).unwrap();
        let ((book, receipt, issue), _) = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                let book = d.insert(Book { year: 2026 })?;
                Ok((
                    book,
                    d.insert(ReceiptRow {
                        book,
                        number: 77,
                        active: true,
                    })?,
                    d.insert(Issue {
                        book,
                        number: 77,
                        count: 1,
                        bound,
                    })?,
                ))
            })
            .and_then(Acted::executed)
            .unwrap();
        let pin = s.pin().unwrap();
        let lot = pin.query(Lots).unwrap().rows()[0].id().unwrap();
        let posting = pin.query(Postings).unwrap().rows()[0].id().unwrap();
        let mut observed = Vec::new();
        for n in [0, 78] {
            let result = s
                .act::<Edit, _>(Run::Fresh, who, None, |d| {
                    if n == 0 {
                        d.set(receipt, ReceiptRow::ACTIVE, false)
                    } else {
                        d.set(receipt, ReceiptRow::NUMBER, n)
                    }
                })
                .map(drop);
            assert!(
                matches!(&result,Err(Error::BrokenReference(b)) if b.subject==issue.id() && b.breach==ReferenceBreach::Withdrawn),
                "{result:?}"
            );
            observed.push(u64::from(result.is_err()));
            assert_eq!(s.pin().unwrap().commit(), pin.commit());
            assert_eq!(calls.load(Ordering::SeqCst), 1);
        }
        let transferred = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                d.set(receipt, ReceiptRow::ACTIVE, false)?;
                d.insert(ReceiptRow {
                    book,
                    number: 77,
                    active: true,
                })
            })
            .and_then(Acted::executed);
        let transfer = u64::from(transferred.is_err());
        let (new, _) = transferred.unwrap();
        assert_eq!(
            s.pin().unwrap().query(Lots).unwrap().rows()[0]
                .id()
                .unwrap(),
            lot
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let reissue = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(new, ReceiptRow::NUMBER, 78)?;
            d.set(issue, Issue::NUMBER, 78)
        });
        let replaced = u64::from(reissue.is_err());
        reissue.unwrap();
        drop(pin);
        drop((s, home));
        let home = open(&disk, config(), &calls);
        let s = home.session(who).unwrap();
        let current = s.pin().unwrap();
        assert_eq!(current.query(Lots).unwrap().rows()[0].id().unwrap(), lot);
        assert_eq!(current.edge::<Debit>(posting, lot).unwrap(), bound);
        assert_eq!(current.edge::<Reserved>(posting, lot).unwrap(), !bound);
        let clear = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.delete(issue)?;
            d.delete(new)
        });
        let released = u64::from(clear.is_err());
        clear.unwrap();
        assert_eq!(observed, vector[..2]);
        assert_eq!([transfer, released, replaced], vector[3..]);
    }
}
