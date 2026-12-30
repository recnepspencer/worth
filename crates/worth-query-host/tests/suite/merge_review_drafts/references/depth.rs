use super::*;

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
fn import_correspondence_trace() {
    use std::fmt::Write;
    let home = open(&RamDisk::new(), config(), &Default::default());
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
                    active: false,
                })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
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
    let mut trace = String::from(
        "{\n  \"#meta\": { \"format\": \"ITF\" },\n  \"vars\": [\"trace\"],\n  \"states\": [",
    );
    for (i, op) in [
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
    ]
    .into_iter()
    .enumerate()
    {
        let mut refused = false;
        match op {
            "start" => {}
            "fork" => {
                b.switch(MAIN).unwrap();
                third = Some(b.create("hotfix").unwrap());
            }
            "merge_conflict_keep" => {
                b.switch(third.unwrap()).unwrap();
                keep_lot(&s, who, book, receipt);
            }
            "main" | "dev" | "withdraw" => {
                let branch = if op == "dev" { dev } else { MAIN };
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
                let from = if matches!(op, "pickThird" | "syncThird") {
                    third.unwrap()
                } else {
                    dev
                };
                let into = if op == "through" {
                    third.unwrap()
                } else {
                    MAIN
                };
                b.switch(from).unwrap();
                s.act::<Edit, _>(Run::Fresh, who, None, |d| {
                    d.insert(Issue {
                        book,
                        number: 7,
                        count: 1,
                        bound: true,
                    })
                })
                .unwrap();
                let selected = s.pin().unwrap().commit();
                b.switch(into).unwrap();
                let before = s.pin().unwrap().commit();
                let result = if op.starts_with("pick") {
                    b.cherry_pick(selected)
                } else {
                    b.merge_branch(from, None, None)
                };
                if let Err(error) = result {
                    assert!(
                        matches!(error,Error::BrokenReference(ref r) if r.breach == ReferenceBreach::Withdrawn),
                        "{error:?}"
                    );
                    assert_eq!(s.pin().unwrap().commit(), before);
                    refused = true;
                } else {
                    let current = lot(into).unwrap();
                    let pin = s.pin().unwrap();
                    assert_ne!(pin.commit(), before);
                    for row in pin.query(Postings).unwrap().rows() {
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
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/relational/import_correspondence.itf.json"
    );
    if std::env::var("WORTH_BLESS_TRACES").as_deref() == Ok("1") {
        std::fs::write(path, &trace).unwrap();
    }
    assert_eq!(trace, std::fs::read_to_string(path).unwrap());
}
