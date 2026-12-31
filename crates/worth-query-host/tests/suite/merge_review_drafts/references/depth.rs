use super::*;
use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::Session;
use worth_query_host::SnapshotRead;

fn inactive_receipt(
    s: &Session<Ledger>,
    who: EntityId,
) -> (EntityRef<Book>, EntityRef<ReceiptRow>) {
    let ((book, receipt), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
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
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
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
            s.act::<Edit, _>(Run::Fresh, who, None, |d| {
                d.insert(Book { year: 2026 + sync })
            })
            .unwrap();
        }
        let into = head();
        let review = branches.review(source);
        assert!(review.is_ok(), "sync {sync}: {review:?}");
        let review = review.unwrap();
        assert!(review.conflicts().is_empty());
        branches
            .merge_branch(source, Some(review.digest()), None)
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
fn reapplying_a_merge_follows_the_selected_lot_through_its_parents() {
    reapply_posting(false);
}

#[test]
fn reapplying_a_merge_cannot_rebind_a_withdrawn_lot_to_its_replacement() {
    reapply_posting(true);
}

fn reapply_posting(replace: bool) {
    let home = open(&RamDisk::new(), config(), &Default::default());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (book, receipt) = inactive_receipt(&s, who);
    let branches = s.branches();
    let head = || s.pin().unwrap().commit();
    let lot = || {
        s.pin().unwrap().query(Lots).unwrap().rows()[0]
            .id()
            .unwrap()
    };
    let active = |value| {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(receipt, ReceiptRow::ACTIVE, value)
        })
        .unwrap();
    };
    let check_posting = |expected| {
        let pin = s.pin().unwrap();
        let postings = pin.query(Postings).unwrap();
        assert_eq!(postings.rows().len(), 1);
        let id = postings.rows()[0].id().unwrap();
        assert_eq!(pin.row(id).unwrap().lot, Some(expected));
        assert!(pin.edge::<Debit>(id, expected).unwrap());
    };

    let dev = branches.create("dev").unwrap();
    branches.switch(MAIN).unwrap();
    let fork = if replace {
        active(true);
        branches.create("hotfix").unwrap()
    } else {
        let fork = branches.create("hotfix").unwrap();
        branches.switch(MAIN).unwrap();
        active(true);
        fork
    };
    branches.switch(MAIN).unwrap();
    let (first, original) = (head(), lot());
    branches.switch(dev).unwrap();
    active(true);
    let (birth, other) = (head(), lot());
    assert_ne!(original, other);
    if !replace {
        branches.switch(fork).unwrap();
        active(true);
        let independent = lot();
        branches.merge_branch(dev, None, None).unwrap();
        assert_eq!(lot(), independent);
        branches.switch(dev).unwrap();
    }
    let (issue, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Issue {
                book,
                number: 7,
                count: 1,
                bound: true,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let source = head();
    check_posting(other);
    branches.switch(MAIN).unwrap();
    branches.merge_branch(dev, None, None).unwrap();
    let selected = head();
    assert_eq!(
        s.commit_info(selected).unwrap().unwrap().parents(),
        &[first, source]
    );
    assert_eq!(lot(), original);
    check_posting(original);
    if replace {
        // Make the intervening merge legal without a surviving posting.
        s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(issue))
            .unwrap();
    }
    branches.switch(fork).unwrap();
    if replace {
        assert_eq!(lot(), original);
        active(false);
        assert!(s.pin().unwrap().query(Lots).unwrap().rows().is_empty());
        active(true);
    }
    let (into, local) = (head(), lot());
    assert_ne!(local, original);
    assert_ne!(local, other);
    assert_eq!(
        branches.divergence(MAIN).unwrap().bases,
        [if replace { first } else { birth }]
    );
    branches.merge_branch(MAIN, None, None).unwrap();
    if !replace {
        check_posting(local);
    }
    s.undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(head(), into);
    assert!(s.pin().unwrap().query(Postings).unwrap().rows().is_empty());
    let result = branches.reapply_undone_merge(selected).map(drop);
    if replace {
        if result.is_ok() {
            check_posting(local);
            panic!("reapplication rebound {original:?} to replacement {local:?}");
        }
        assert!(
            matches!(&result, Err(Error::BrokenReference(b)) if b.subject == issue.id() && b.breach == ReferenceBreach::Withdrawn),
            "{result:?}"
        );
        assert_eq!(head(), into);
        assert!(s.pin().unwrap().query(Postings).unwrap().rows().is_empty());
    } else {
        result.unwrap();
        check_posting(local);
        let record = s.commit_info(head()).unwrap().unwrap();
        assert_eq!(record.parents(), &[into, source]);
        assert_eq!(record.replayed_from(), Some(selected));
    }
    assert_eq!(lot(), local);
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
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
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
                s.act::<Edit, _>(Run::Fresh, who, None, |d| {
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
                s.act::<Edit, _>(Run::Fresh, who, None, |d| {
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
                    gesture.take().unwrap().adopt().map(drop)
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
                        matches!(error,Error::BrokenReference(ref r) if r.breach == ReferenceBreach::Withdrawn),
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
