use super::withdrawal::keep_lot;
use super::*;
use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::Session;
use worth_query_host::SnapshotRead;
use worth_query_ops::{OpsReadExt, OpsSessionExt};

fn inactive_receipt(
    s: &Session<Ledger>,
    who: EntityId,
) -> (EntityRef<Book>, EntityRef<ReceiptRow>) {
    let ((book, receipt), _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let book = d.insert(Book { year: 2026 })?;
            Ok((
                book,
                d.insert(ReceiptRow {
                    book,
                    number: 7,
                    active: false,
                })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    (book, receipt)
}

#[test]
fn four_syncs_keep_every_posting_on_the_receiving_lot() {
    successive_merges(false);
}

#[test]
fn alternating_syncs_keep_the_accepted_pair_in_both_directions() {
    successive_merges(true);
}

fn successive_merges(alternate: bool) {
    let home = open(&RamDisk::new(), config(), &Default::default());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (book, receipt) = inactive_receipt(&s, who);
    let branches = s.branches();
    let dev = branches.create("dev").unwrap();
    let head = || s.pin().unwrap().commit();
    let lot = || {
        s.pin().unwrap().query(Lots).unwrap().rows()[0]
            .id()
            .unwrap()
    };
    let activate = |branch| {
        branches.switch(branch).unwrap();
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.set(receipt, ReceiptRow::ACTIVE, true)
        })
        .unwrap();
        lot()
    };
    let main_lot = activate(MAIN);
    let dev_lot = activate(dev);
    assert_ne!(main_lot, dev_lot);
    for sync in 1..=if alternate { 3 } else { 4 } {
        let (target, source, expected) = if alternate && sync == 2 {
            (dev, MAIN, dev_lot)
        } else {
            (MAIN, dev, main_lot)
        };
        branches.switch(source).unwrap();
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.insert(Issue {
                book,
                number: 7,
                count: 1,
                bound: true,
            })
        })
        .unwrap();
        let from = head();
        branches.switch(target).unwrap();
        if alternate {
            s.act(Run::fresh(who, Edit {}), |d, _| {
                d.insert(Book { year: 2026 + sync })
            })
            .unwrap();
        }
        let into = head();
        let review = branches.review(worth_query_host::ReviewTarget::Merge(source));
        assert!(review.is_ok(), "sync {sync}: {review:?}");
        let review = review.unwrap();
        assert!(review.conflicts().is_empty());
        branches
            .merge_branch(source, Some(review.digest().unwrap()), None)
            .unwrap();
        assert_eq!(
            s.commit_info(head()).unwrap().unwrap().parents(),
            &[into, from]
        );
        assert_eq!(lot(), expected);
        let pin = s.pin().unwrap();
        let posts = pin.query(Postings).unwrap();
        assert_eq!(u64::try_from(posts.rows().len()).unwrap(), sync);
        for post in posts.rows() {
            let id = post.id().unwrap();
            assert_eq!(pin.row(id).unwrap().lot, Some(expected));
            assert!(pin.edge::<Debit>(id, expected).unwrap());
        }
    }
}

#[test]
fn import_correspondence_trace() {
    history(
        Some("import_correspondence.itf.json"),
        &[
            "start",
            "dev",
            "main",
            "fork",
            "withdraw",
            "merge_conflict_keep",
            "main",
            "merge_accept",
            "through",
            "syncThird",
            "pickThird",
            "sync",
            "sync",
            "pickMain",
        ],
        &["syncThird", "pickThird"],
    );
}

#[test]
fn a_pick_before_the_first_merge_uses_the_development_lot() {
    history(None, &["start", "main", "dev", "pickDev"], &[]);
}

#[test]
fn a_backport_before_the_first_merge_uses_the_main_lot() {
    history(
        Some("import_pick.itf.json"),
        &["start", "dev", "main", "pickMain"],
        &[],
    );
}

#[test]
fn a_pick_after_actual_withdrawal_cannot_rebind_the_original_lot() {
    history(
        None,
        &["start", "main", "fork", "deactivate", "main", "pickThird"],
        &["pickThird"],
    );
}

#[test]
fn adoption_cannot_rebind_a_restored_lot_after_withdrawal() {
    history(
        Some("import_restored_gesture.itf.json"),
        &[
            "start",
            "main",
            "deactivate",
            "gesture",
            "restore",
            "postThird",
            "main",
            "adopt",
        ],
        &["adopt"],
    );
}

#[test]
fn adoption_transports_independent_births_to_the_parent_lot() {
    history(
        Some("import_fresh_gesture.itf.json"),
        &["start", "gesture", "third", "postThird", "main", "adopt"],
        &[],
    );
}

fn history(name: Option<&str>, ops: &[&str], refusals: &[&str]) {
    use std::fmt::Write;
    let home = open(&RamDisk::new(), config(), &Default::default());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (book, receipt) = inactive_receipt(&s, who);
    let b = s.branches();
    let dev = b.create("dev").unwrap();
    let mut third = None;
    let mut births = Vec::new();
    let lot = |branch| {
        b.switch(branch).unwrap();
        let pin = s.pin().unwrap();
        // Observe only the address at number 7.
        if pin.row(receipt).unwrap().number != 7 {
            return None;
        }
        pin.query(Lots)
            .unwrap()
            .rows()
            .first()
            .map(|r| r.id().unwrap())
    };
    let post = || {
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.insert(Issue {
                book,
                number: 7,
                count: 1,
                bound: true,
            })
        })
        .unwrap();
        let pin = s.pin().unwrap();
        let source = pin.query(Lots).unwrap().rows()[0].id().unwrap();
        let postings = pin.query(Postings).unwrap();
        assert!(!postings.rows().is_empty());
        for row in postings.rows() {
            let id = row.id().unwrap();
            assert_eq!(pin.row(id).unwrap().lot, Some(source));
            assert!(pin.edge::<Debit>(id, source).unwrap());
        }
    };
    let mut trace = String::from(
        "{\n  \"#meta\": { \"format\": \"ITF\" },\n  \"vars\": [\"trace\"],\n  \"states\": [",
    );
    let mut gesture = None;
    let mut withdrawal = None;
    for (i, &op) in ops.iter().enumerate() {
        let mut refused = false;
        match op {
            "start" => {}
            "deactivate" => {
                let old = lot(MAIN).unwrap();
                s.act(Run::fresh(who, Edit {}), |d, _| {
                    d.set(receipt, ReceiptRow::ACTIVE, false)
                })
                .unwrap();
                assert_eq!(lot(MAIN), None);
                withdrawal = Some((s.pin().unwrap().commit(), old));
            }
            "gesture" => {
                b.switch(MAIN).unwrap();
                let g = s.begin_gesture().unwrap();
                third = Some(g.branch());
                gesture = Some(g);
            }
            "restore" => {
                let (commit, old) = withdrawal.unwrap();
                b.switch(third.unwrap()).unwrap();
                b.revert_commit(commit).unwrap();
                assert_eq!(lot(third.unwrap()), Some(old));
            }
            "postThird" => {
                b.switch(third.unwrap()).unwrap();
                post();
            }
            "fork" => {
                b.switch(MAIN).unwrap();
                third = Some(b.create("hotfix").unwrap());
            }
            "merge_conflict_keep" => {
                b.switch(third.unwrap()).unwrap();
                keep_lot(&s, who, book, receipt);
            }
            "main" | "dev" | "third" | "withdraw" => {
                let branch = match op {
                    "dev" => dev,
                    "third" => third.unwrap(),
                    _ => MAIN,
                };
                b.switch(branch).unwrap();
                s.act(Run::fresh(who, Edit {}), |d, _| {
                    d.set(receipt, ReceiptRow::ACTIVE, true)?;
                    d.set(
                        receipt,
                        ReceiptRow::NUMBER,
                        if op == "withdraw" { 8 } else { 7 },
                    )
                })
                .unwrap();
                if op != "withdraw" {
                    let id = lot(branch).unwrap();
                    assert!(!births.iter().any(|(seen, _)| *seen == id));
                    births.push((id, 2 * i - 1));
                }
            }
            _ => {
                let (from, into) = match op {
                    "pickThird" | "syncThird" | "adopt" => (third.unwrap(), MAIN),
                    "through" => (dev, third.unwrap()),
                    "pickDev" => (MAIN, dev),
                    _ => (dev, MAIN),
                };
                let target = lot(into).unwrap();
                let source = lot(from).unwrap();
                assert_ne!(source, target);
                if op != "adopt" {
                    post();
                }
                let selected = s.pin().unwrap().commit();
                b.switch(into).unwrap();
                let before = s.pin().unwrap().commit();
                let result = if op == "adopt" {
                    third = None;
                    gesture.take().unwrap().adopt(None).map(drop)
                } else if op.starts_with("pick") {
                    b.cherry_pick(selected).map(drop)
                } else {
                    b.merge_branch(from, None, None).map(drop)
                };
                if result.is_ok() && refusals.contains(&op) {
                    let pin = s.pin().unwrap();
                    let id = pin.query(Postings).unwrap().rows()[0].id().unwrap();
                    panic!(
                        "{op} succeeded from {source:?} to {target:?} with posting bound to {:?}",
                        pin.row(id).unwrap().lot
                    );
                }
                assert_eq!(
                    result.is_err(),
                    refusals.contains(&op),
                    "{op} returned {result:?}"
                );
                if let Err(error) = result {
                    assert!(
                        matches!(worth_query_runtime::error_inner(&error),worth_query_runtime::ErrorInner::BrokenReference(r) if r.breach == ReferenceBreach::Withdrawn),
                        "{error:?}"
                    );
                    assert_eq!(s.pin().unwrap().commit(), before);
                    refused = true;
                } else {
                    let current = lot(into).unwrap();
                    assert_eq!(current, target);
                    let pin = s.pin().unwrap();
                    assert_ne!(pin.commit(), before);
                    let postings = pin.query(Postings).unwrap();
                    assert!(!postings.rows().is_empty());
                    for row in postings.rows() {
                        let id = row.id().unwrap();
                        assert_eq!(pin.row(id).unwrap().lot, Some(current));
                        assert!(pin.edge::<Debit>(id, current).unwrap());
                    }
                }
            }
        }
        let label = |branch| {
            lot(branch).map_or(0, |id| {
                births.iter().find(|(seen, _)| *seen == id).unwrap().1
            })
        };
        let (main, development, other) = (label(MAIN), label(dev), third.map_or(0, label));
        if i > 0 {
            trace.push(',');
        }
        write!(trace,r##"
    {{ "#meta": {{ "index": {i} }}, "op": "{op}", "main": {{ "#bigint": "{main}" }}, "dev": {{ "#bigint": "{development}" }}, "third": {{ "#bigint": "{other}" }}, "refused": {refused} }}"##).unwrap();
    }
    trace.push_str("\n  ]\n}\n");
    let Some(name) = name else {
        return;
    };
    let path = format!(
        "{}/../../proofs/quint/relational/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    if std::env::var("WORTH_BLESS_TRACES").as_deref() == Ok("1") {
        std::fs::write(&path, &trace).unwrap();
    }
    assert_eq!(trace, std::fs::read_to_string(path).unwrap());
}

mod reapplication;
