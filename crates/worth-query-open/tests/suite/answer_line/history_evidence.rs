use super::*;
use worth_query_ops::PinnedSnapshotOpsExt;

#[test]
fn persisted_lines_match_the_lean_vector() {
    let mut seen = Vec::new();
    let (_home, s, row) = world(&RamDisk::new(), clock());
    let foreign = s.branches().create("elsewhere").unwrap();
    let line = ask(&s, row);
    let asking = s.pin().unwrap().commit();
    seen.push(verdict(&s, line));
    apply(&s, InspectOp::SetPartColor { row, color: 1 });
    apply(
        &s,
        InspectOp::SetPartArea {
            row,
            x: CanonicalF64::from_f64(4.).unwrap(),
        },
    );
    seen.push(verdict(&s, line));
    apply(&s, InspectOp::SetPartLength { row, length: 8 });
    apply(&s, InspectOp::SetPartLength { row, length: 7 });
    seen.push(verdict(&s, line));
    // A fresh reader has no checked prefix for this line.
    let reader = _home.session(principal(&_home, "reader", OWNER)).unwrap();
    seen.push(verdict(&reader, line));
    s.branches().switch(foreign).unwrap();
    s.branches().cherry_pick(asking).unwrap();
    assert_eq!(s.pin().unwrap().view(line).unwrap(), row);
    seen.push(verdict(&s, line));

    let (_home, s, row) = world(&RamDisk::new(), clock());
    let line = ask(&s, row);
    let inserted = apply(
        &s,
        InspectOp::InsertPartKeyed {
            key: text("missing"),
        },
    )
    .parts[0];
    assert_eq!(
        inserted,
        Row::keyed(SCOPE, &TextKey(text("missing"))).unwrap()
    );
    apply(&s, InspectOp::DeletePart { row: inserted });
    seen.push(verdict(&s, line));

    let (_home, s, row) = world(&RamDisk::new(), clock());
    let line = ask(&s, row);
    apply(
        &s,
        InspectOp::SetPartArea {
            row,
            x: CanonicalF64::from_f64(0.).unwrap(),
        },
    );
    apply(
        &s,
        InspectOp::SetPartArea {
            row,
            x: CanonicalF64::from_f64(8.).unwrap(),
        },
    );
    seen.push(verdict(&s, line));
    seen.extend([
        merged(false, false),
        merged(true, false),
        merged(true, true),
    ]);

    let time = clock();
    let (_home, s, row) = world(&RamDisk::new(), time.clone());
    let line = ask(&s, row);
    for _ in 0..3 {
        time.advance(Duration::from_micros(1)).unwrap();
        seen.push(verdict(&s, line));
    }
    let lean =
        include_str!("../../../../../proofs/lean/composition/durable_answers/AnswerLine.lean");
    let vector = lean
        .split_once("def lineVector : List Nat := ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    let codes: Vec<_> = seen
        .iter()
        .map(|v| match v {
            Current => 0,
            Retired => 1,
            Expired => 2,
            ForeignLine => 3,
        })
        .collect();
    assert_eq!(format!("{codes:?}"), vector, "{seen:?}");
}

#[test]
fn moving_scope_retires_a_whole_relation_observation() {
    let (home, s, row) = world(&RamDisk::new(), clock());
    let other = movable(&home, &s);
    let line = ask_links(&s, row);
    apply(
        &s,
        InspectOp::MovePartScope {
            row: other,
            scope: EDITED_ELSEWHERE[0].get(),
        },
    );
    assert_eq!(verdict(&s, line), Retired);
}

#[test]
fn imported_relation_evidence_crosses_the_epoch_from_the_source() {
    let (home, s, row) = world(&RamDisk::new(), clock());
    let other = movable(&home, &s);
    let source = s.branches().create("source").unwrap();
    s.branches().switch(source).unwrap();
    let line = ask_links(&s, row);
    s.branches().switch(MAIN).unwrap();
    apply(
        &s,
        InspectOp::MovePartScope {
            row: other,
            scope: EDITED_ELSEWHERE[0].get(),
        },
    );
    let review = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    s.branches()
        .merge_branch(source, Some(review.digest().unwrap()), None)
        .unwrap();
    assert_eq!(verdict(&s, line), Retired);
}

#[test]
fn an_unrelated_history_page_costs_the_same_for_one_or_fifty_children() {
    // Independent homes start with the same cold prefix for both walks.
    let measure = |count: u64, unrelated| {
        let (_home, s, subject) = world(&RamDisk::new(), clock());
        let batch = apply(&s, InspectOp::SeedBatch { count }).batches[0];
        let line = s
            .act(Run::fresh(RequestBatchMeasurement { batch }))
            .and_then(Acted::executed)
            .unwrap()
            .0;
        if unrelated {
            apply(
                &s,
                InspectOp::SetPartColor {
                    row: subject,
                    color: 3,
                },
            );
        }
        let (cost, _) = s
            .pin()
            .unwrap()
            .compute_job(
                budget(1_000_000, 1 << 24),
                CancellationSource::new().token(),
            )
            .unwrap()
            .run(|ctx| {
                assert!(matches!(ctx.standing(line)?,
                    Some(Standing::Current { value: answer, .. }) if answer == count * 7));
                Ok(ctx.work().ledger().work_units())
            })
            .unwrap();
        let last = Row::keyed(SCOPE, &TextKey(text(&format!("p{}", count - 1)))).unwrap();
        apply(
            &s,
            InspectOp::SetPartLength {
                row: last,
                length: 8,
            },
        );
        assert_eq!(verdict(&s, line), Retired);
        cost
    };
    let cost = |count| measure(count, true) - measure(count, false);
    let single = cost(1);
    assert!(single > 1);
    assert_eq!(single, cost(50));
}
