pub(super) mod world;
use super::fixture::{config, principal, OWNER};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use world::*;
use worth_query_host::{Acted, Error, RamDisk, ReferenceBreach, Run, SnapshotRead};
#[test]
fn cannot_withdraw_a_posted_lot() {
    use std::fmt::Write;
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let mut home = open(&disk, config(), &calls);
    let who = principal(&home, "keeper", OWNER);
    let mut s = home.session(who).unwrap();
    let ((book, receipt, issue), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { year: 2026 })?;
            let receipt = d.insert(ReceiptRow {
                book,
                number: 1,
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
    let pin = s.pin().unwrap();
    let posting = pin.query(Postings).unwrap().rows()[0].id().unwrap();
    let lot = pin.row(posting).unwrap().lot.unwrap();
    let head = pin.commit();
    drop(pin);
    let mut trace = String::from(
        "{\n  \"#meta\": { \"format\": \"ITF\" },\n  \"vars\": [\"trace\"],\n  \"states\": [",
    );
    let mut history = Vec::new();
    for (i, op) in ["start", "withdraw", "restore", "withdraw", "transfer"]
        .into_iter()
        .enumerate()
    {
        let mut refused = false;
        match op {
            "withdraw" => {
                let error = s
                    .act::<Edit, _>(Run::Fresh, who, None, |d| {
                        d.set(receipt, ReceiptRow::ACTIVE, false)
                    })
                    .err()
                    .unwrap();
                assert!(
                    matches!(&error,Error::BrokenReference(b) if b.row=="stock.posting" && b.field=="lot" && b.subject==issue.id() && b.breach==ReferenceBreach::Withdrawn),
                    "{error:?}"
                );
                refused = true;
            }
            "restore" => {
                home.checkpoint().unwrap();
                drop((s, home));
                home = open(&disk, config(), &calls);
                s = home.session(who).unwrap();
            }
            "transfer" => {
                s.act::<Edit, _>(Run::Fresh, who, None, |d| {
                    d.set(receipt, ReceiptRow::ACTIVE, false)?;
                    d.insert(ReceiptRow {
                        book,
                        number: 1,
                        active: true,
                    })
                })
                .unwrap();
            }
            _ => {}
        }
        let pin = s.pin().unwrap();
        if op != "transfer" {
            assert_eq!(pin.commit(), head);
        }
        let p = pin.row(posting).unwrap();
        let same = p.lot == Some(lot);
        let linked = pin.edge::<Debit>(posting, lot).unwrap();
        assert!(same && linked);
        assert_eq!(pin.row(lot).unwrap().units - p.units, 18);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        history.push(u64::from(refused));
        if i != 0 {
            trace.push(',');
        }
        write!(trace,r##"
    {{ "#meta": {{ "index": {i} }}, "op": "{op}", "linked": {linked}, "same": {same}, "refused": {refused} }}"##).unwrap();
    }
    trace.push_str("\n  ]\n}\n");
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/relational/reference_history.itf.json"
    );
    if std::env::var("WORTH_BLESS_TRACES").as_deref() == Ok("1") {
        std::fs::write(path, &trace).unwrap();
    }
    assert_eq!(trace, std::fs::read_to_string(path).unwrap());
    use crate::suite::lean_vectors::{definition, numbers};
    assert_eq!(
        history,
        numbers(definition(
            include_str!("../../../../proofs/lean/composition/reference_cohort/CohortSignal.lean"),
            "historyVector"
        ))
    );
}
