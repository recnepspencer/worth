use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::stock_ledger::world::*;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_host::{Acted, Run, SnapshotRead};
use worth_query_open::RamDisk;
use worth_query_ops::OpsReadExt;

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
                .act(Run::fresh(SeedReceipt { number: 7 }))
                .and_then(Acted::executed)
                .unwrap();
            if checkpoint {
                worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            }
            let (issues, _) = s
                .act(Run::fresh(AddManyIssues {
                    book,
                    number: 7,
                    count: count as u64,
                    bound,
                }))
                .and_then(Acted::executed)
                .unwrap();
            let head = s.pin().unwrap().commit();
            drop((s, home));
            let home = open(&disk, config(), &calls);
            let s = home.session(who).unwrap();
            let failed = s
                .act(Run::fresh(SetReceiptActive {
                    receipt,
                    active: false,
                }))
                .err()
                .unwrap();
            let _subject = issues.iter().map(|x| x.id()).min().unwrap();
            let _field = if bound { "lot" } else { "stock.reserved" };
            assert!(
                matches!(&failed, __e if __e.code() == "REL_BROKEN_REFERENCE"),
                "{failed:?}"
            );
            assert_eq!(calls.load(Ordering::SeqCst), count);
            assert_eq!(s.pin().unwrap().commit(), head);
            s.act(Run::fresh(ClearIssuesAndDeactivate {
                issues: worth_query_decl::BoundedVec::new(issues).unwrap(),
                receipt,
            }))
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
            .act(Run::fresh(SeedReceiptAndIssue { number: 77, bound }))
            .and_then(Acted::executed)
            .unwrap();
        let pin = s.pin().unwrap();
        let lot = pin.query(Lots).unwrap().rows()[0].id().unwrap();
        let posting = pin.query(Postings).unwrap().rows()[0].id().unwrap();
        let mut observed = Vec::new();
        for n in [0, 78] {
            let result = if n == 0 {
                s.act(Run::fresh(SetReceiptActive {
                    receipt,
                    active: false,
                }))
                .map(drop)
            } else {
                s.act(Run::fresh(SetReceiptNumber { receipt, number: n }))
                    .map(drop)
            };
            assert!(
                matches!(&result, Err(__e) if __e.code() == "REL_BROKEN_REFERENCE"),
                "{result:?}"
            );
            observed.push(u64::from(result.is_err()));
            assert_eq!(s.pin().unwrap().commit(), pin.commit());
            assert_eq!(calls.load(Ordering::SeqCst), 1);
        }
        let transferred = s
            .act(Run::fresh(TransferReceipt {
                book,
                old_receipt: receipt,
                number: 77,
            }))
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
        let reissue = s.act(Run::fresh(ReissueBoth {
            receipt: new,
            issue,
            number: 78,
        }));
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
        let clear = s.act(Run::fresh(ClearIssueAndReceipt {
            issue,
            receipt: new,
        }));
        let released = u64::from(clear.is_err());
        clear.unwrap();
        assert_eq!(observed, vector[..2]);
        assert_eq!([transfer, released, replaced], vector[3..]);
    }
}
