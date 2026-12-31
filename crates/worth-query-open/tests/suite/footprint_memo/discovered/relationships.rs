use super::*;
use worth_query_ops::OpsReadExt;
use worth_query_ops::PinnedSnapshotOpsExt;

#[test]
fn keyed_children_follow_the_owner_across_preview_and_commit() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let seeded = edit(
        &s,
        vec![
            BatchOp::Edit(EditOp::InsertNode {
                scope_raw: None,
                value: 1,
            }),
            BatchOp::Edit(EditOp::InsertNode {
                scope_raw: None,
                value: 2,
            }),
        ],
    );
    let (a, b) = (seeded.nodes[0], seeded.nodes[1]);
    let observe = || total(&home, &s.pin().unwrap(), &Tally::Keyed(a));
    assert_eq!(observe(), (1, 0));
    let insert_op = |parent| {
        BatchOp::Edit(EditOp::InsertChild {
            scope_raw: None,
            parent,
            key: worth_query_decl::BoundedString::new("x").unwrap(),
            value: 3,
        })
    };
    // A new child under another owner leaves this absence valid.
    let other = edit(&s, vec![insert_op(b)]).children[0];
    assert_eq!(observe(), (0, 0));
    edit(
        &s,
        vec![BatchOp::Edit(EditOp::SetChildValue {
            child: other,
            value: 9,
        })],
    );
    assert_eq!(observe(), (0, 0));
    s.preview(
        worth_query_host::Run::fresh(Batch {
            ops: worth_query_decl::BoundedVec::new(vec![insert_op(a)]).unwrap(),
        }),
        |out, p| {
            let id = out.children[0];
            assert_eq!(p.get_child::<Child>(a, &TextKey::new("x"))?, Some(id));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(observe(), (0, 0));
    let id = edit(&s, vec![insert_op(a)]).children[0];
    assert_eq!(observe(), (1, 1));
    let pin = s.pin().unwrap();
    assert_eq!(
        pin.get_child::<Child>(a, &TextKey::new("x")).unwrap(),
        Some(id)
    );
    assert_eq!(pin.get_child::<Child>(a, &TextKey::new("y")).unwrap(), None);
    edit(
        &s,
        vec![BatchOp::Edit(EditOp::DeleteChild {
            scope_raw: None,
            child: other,
        })],
    );
    assert_eq!(observe(), (0, 1));
    edit(
        &s,
        vec![BatchOp::Edit(EditOp::DeleteChild {
            scope_raw: None,
            child: id,
        })],
    );
    assert_eq!(observe(), (0, 0)); // The original absence is valid again.
}

#[test]
fn lazy_attachment_reads_are_bounded_released_and_skipped_on_hits() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let actor = principal(&home, "editor", EDITOR);
    let s = home.session(actor).unwrap();
    let mut writer = s.upload_blob().unwrap();
    writer.push(b"abcd").unwrap();
    let upload = writer.commit().unwrap();
    let blob = InlineBytes::new(
        worth_query_decl::lowering::encode_column(&upload)
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    let id = edit(
        &s,
        vec![BatchOp::Edit(EditOp::InsertVaultWithBlob { blob })],
    )
    .vaults[0];
    let drawing = u64::from(u32::from_le_bytes(*b"abcd"));
    let observe = |home: &Home<Parts>| {
        let pin = home.session(actor).unwrap().pin().unwrap();
        total(home, &pin, &Tally::Drawing(id, 4))
    };
    assert_eq!(observe(&home), (1, drawing));
    assert_eq!(observe(&home), (0, drawing));
    drop(s);
    home.close().unwrap();
    drop(home);
    let (home, interlude) = held(&disk);
    assert_eq!(observe(&home), (0, drawing));
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let withheld = viewer.pin().unwrap().once::<Total>(Tally::Drawing(id, 4));
    assert!(matches!(withheld, Err(ref e) if e.code() == "HOST_WITHHELD"));
    let pin = home.session(actor).unwrap().pin().unwrap();
    let refused = pin.once::<Total>(Tally::Drawing(id, 3));
    assert_eq!(
        refused.unwrap_err().interruption(),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
    // A bound it was never asked under, so that it runs.
    let opened = || pin.once::<Total>(Tally::Drawing(id, 5));
    let result = interlude.during(opened, || {
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"editor"),
            )
        })
        .unwrap();
    });
    assert!(
        matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{result:?}"
    );
}

#[test]
fn incoming_discovery_follows_only_the_returned_rows_in_a_composed_batch() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let seeded = edit(&s, vec![BatchOp::SeedIncomingPair]);
    let (from, to) = (seeded.nodes[0], seeded.nodes[1]);
    let observe = || {
        let pin = s.pin().unwrap();
        let ask = || pin.once::<Total>(Tally::Incoming(to)).unwrap();
        let (value, ran) = runs::<Parts, Total, _>(&home, &pin, ask);
        (ran, value)
    };
    assert_eq!(observe(), (1, 4));
    edit(
        &s,
        vec![BatchOp::Edit(EditOp::SetNodeValue {
            node: to,
            value: 11,
        })],
    );
    assert_eq!(observe(), (0, 4));
    edit(
        &s,
        vec![BatchOp::Edit(EditOp::SetNodeValue {
            node: from,
            value: 12,
        })],
    );
    assert_eq!(observe(), (1, 12));
    edit(&s, vec![BatchOp::Connect(ConnectOp::Unrelate { from, to })]);
    assert_eq!(observe(), (1, 0));
}

#[test]
fn a_hidden_child_and_an_absent_child_leave_the_same_public_reading() {
    let world = |hidden_child: bool| {
        let home = open(&RamDisk::new());
        let writer = principal(&home, "writer", EDITOR);
        let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
        let private = ScopeKey::named("private");
        grant(
            &home,
            ("private", writer),
            EDITOR,
            GrantTarget::Scope(private),
        );
        let editor = home.session(writer).unwrap();
        let seeded = edit(
            &editor,
            vec![
                BatchOp::Edit(EditOp::InsertNode {
                    scope_raw: None,
                    value: 7,
                }),
                BatchOp::Edit(EditOp::InsertNode {
                    scope_raw: Some(private.get()),
                    value: 8,
                }),
            ],
        );
        let (visible, hidden) = (seeded.nodes[0], seeded.nodes[1]);
        let observe = || {
            let pin = reader.pin().unwrap();
            let ask = || pin.once::<Single>(Tally::Node(visible)).unwrap();
            let (value, ran) = runs::<Parts, Single, _>(&home, &pin, ask);
            (ran, value, pin.disclosure_fingerprint().unwrap())
        };
        let (ran, value, posture) = observe();
        assert_eq!((ran, value), (1, 7));
        let child = hidden_child.then(|| {
            edit(
                &editor,
                vec![BatchOp::Edit(EditOp::InsertChild {
                    scope_raw: Some(private.get()),
                    parent: hidden,
                    key: worth_query_decl::BoundedString::new("one").unwrap(),
                    value: 1,
                })],
            )
            .children[0]
        });
        assert_eq!(observe(), (0, 7, posture));
        let pin = reader.pin().unwrap();
        assert_eq!(
            pin.get_child::<Child>(hidden, &TextKey::new("one"))
                .unwrap(),
            None
        );
        if let Some(child) = child {
            edit(
                &editor,
                vec![BatchOp::Edit(EditOp::DeleteChild {
                    scope_raw: Some(private.get()),
                    child,
                })],
            );
        }
        let (ran, value, next) = observe();
        assert_eq!((ran, value, next), (0, 7, posture));
        (ran, value.to_le_bytes(), next)
    };
    assert_eq!(world(false), world(true));
}

#[test]
fn selected_fields_and_empty_regions_follow_the_proved_vector() {
    const MODEL: &str =
        include_str!("../../../../../../proofs/lean/HostSoundness/DynamicReads.lean");
    let ops = numbers(definition(MODEL, "selectionScript"));
    let expected: Vec<_> = items(vector(MODEL, "selection_vector"))
        .into_iter()
        .map(|step| {
            let [runs, value]: [u64; 2] = numbers(step).try_into().unwrap();
            (runs, value)
        })
        .collect();
    for reopen in [false, true] {
        assert_eq!(
            super::super::selection::selection_trace(&ops, reopen),
            expected
        );
    }
}

#[test]
fn cold_neighbour_comparison_reuses_shared_endpoints_and_detects_a_removed_link() {
    use std::io::Write;
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let seeded = edit(&s, vec![BatchOp::SeedTwoHops]);
    let (root, owner, end) = (seeded.nodes[0], seeded.nodes[1], seeded.nodes[2]);
    let question = Tally::TwoHops(root);
    assert_eq!(total(&home, &s.pin().unwrap(), &question), (1, 512));
    // The saved answer now has a different basis. Every adjacency must
    // still be checked even though the edit changes no edge.
    edit(
        &s,
        vec![BatchOp::Edit(EditOp::SetNodeValue {
            node: root,
            value: 2,
        })],
    );
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let s = home.session(who).unwrap();
    let pin = s.pin().unwrap();
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    let cost = allocation_counter::measure(|| {
        let ask = || pin.once::<Total>(question.clone()).unwrap();
        assert_eq!(runs::<_, Total, _>(&home, &pin, ask), (512, 0));
    });
    let after = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    assert_eq!(after.durable_lookups - before.durable_lookups, 1);
    assert_eq!(after.compared - before.compared, 65);
    writeln!(
        std::io::stderr().lock(),
        "cold adjacency allocations={} bytes={}",
        cost.count_total,
        cost.bytes_total
    )
    .unwrap();
    // Shared endpoints cost about 1.44 MB here. Reopening disclosure
    // for each probe cost 2.30 MB with the same 65 observations.
    assert!(
        cost.bytes_total < 1_900_000,
        "cold neighbour comparison allocated {} bytes, expected fewer than 1,900,000",
        cost.bytes_total
    );
    drop(pin);
    edit(
        &s,
        vec![BatchOp::Connect(ConnectOp::Unrelate {
            from: owner,
            to: end,
        })],
    );
    assert_eq!(total(&home, &s.pin().unwrap(), &question), (1, 511));
}
