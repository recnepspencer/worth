//! Keep one inbound edge on the departing lot while the unrelated lot
//! grows to 99,999 postings in the same disclosure class.
#[path = "../../../../crates/worth-query-open/tests/suite/stock_ledger/world.rs"]
mod world;
use cad_graph_court::allocations_during;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use world::*;
use worth_query_decl::{Ability, Rights, ScopeKey, Timestamp};
use worth_query_host::{Acted, Grant, GrantTarget, HomeId, Run, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, StoragePolicy};

#[test]
fn one_withdrawal_among_a_hundred_thousand_postings() {
    let disk = RamDisk::new();
    let config = || {
        // RamDisk copies the entire active log segment at every sync.
        // Keep that setup cost bounded while posting the unrelated rows.
        HomeConfig::new(
            HomeId::from_bytes([17; 16]),
            Arc::new(ManualClock::new(Timestamp::from_unix_micros(5))),
            CursorKey::new([42; 32]),
        )
        .storage(StoragePolicy {
            segment_bytes: 1 << 20,
            ..Default::default()
        })
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open(&disk, config(), &calls);
    let who = home
        .govern(|tx| tx.set_principal(b"clerk", true))
        .unwrap()
        .0;
    for (id, target) in [
        (b"scope", GrantTarget::Scope(ScopeKey::DEFAULT)),
        (b"trunk", GrantTarget::Branch(MAIN)),
    ] {
        let rights = Rights::of(&[
            Ability::Read,
            Ability::Write,
            Ability::Enter,
            Ability::Commit,
            Ability::ReadSensitive,
        ]);
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(id),
                who,
                rights,
                target,
            ))
        })
        .unwrap();
    }
    let s = home.session(who).unwrap();
    let ((book, receipt, issue), _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let book = d.insert(Book { year: 2026 })?;
            let receipt = d.insert(ReceiptRow {
                book,
                number: 1,
                active: true,
            })?;
            d.insert(ReceiptRow {
                book,
                number: 2,
                active: true,
            })?;
            let issue = d.insert(Issue {
                book,
                number: 1,
                count: 1,
                bound: true,
            })?;
            Ok((book, receipt, issue))
        })
        .and_then(Acted::executed)
        .unwrap();
    let mut baseline = None;
    for batch in 0..100 {
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.insert(Issue {
                book,
                number: 2,
                count: if batch == 0 { 999 } else { 1000 },
                bound: true,
            })
        })
        .unwrap();
        if batch != 9 && batch != 99 {
            continue;
        }
        let head = s.pin().unwrap().commit();
        let before = calls.load(Ordering::SeqCst);
        let (result, alloc) = allocations_during(|| {
            s.act(Run::fresh(who, Edit {}), |d, _| {
                d.set(receipt, ReceiptRow::ACTIVE, false)
            })
        });
        let err = result.unwrap_err();
        assert_eq!(err.code(), "REL_BROKEN_REFERENCE");
        let text = err.to_string();
        assert!(
            text.contains(&issue.id().to_string()) && text.contains("Withdrawn"),
            "{text}"
        );
        assert_eq!(calls.load(Ordering::SeqCst), before);
        assert_eq!(s.pin().unwrap().commit(), head);
        eprintln!(
            "{} postings, one incident edge, {alloc:?}",
            (batch + 1) * 1000
        );
        let prior = baseline.get_or_insert(alloc);
        assert!(
            alloc.count <= prior.count * 2 && alloc.bytes <= prior.bytes * 2,
            "{prior:?} -> {alloc:?}"
        );
    }
}
