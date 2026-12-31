use super::*;

#[test]
fn emitted_members_exchange_keys_then_withdraw_and_reenter() {
    let (home, s) = world(&RamDisk::new());
    let seeded = edit(
        &s,
        vec![WaveOp::SeedOrderAndCarriers {
            number: 1,
            carriers: vec![1, 1, 2],
        }],
    );
    let (order, a, b, c) = (
        seeded.orders[0],
        seeded.lines[0],
        seeded.lines[1],
        seeded.lines[2],
    );
    let loads = || {
        let pin = s.pin().unwrap();
        [1, 2].map(|n| {
            pin.output::<Count>(&worth_query_decl::lowering::GroupRef::<Loads>::new(
                order,
                (n,),
            ))
            .unwrap()
        })
    };
    let stats = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .settlement_stats::<Count>(None)
            .unwrap()
    };
    assert_eq!(loads(), [Some(1), Some(1)]);
    let first = zone(&s, 1).unwrap();
    let before = stats();
    edit(
        &s,
        vec![WaveOp::SetCarrier {
            line: b,
            carrier: 2,
        }],
    );
    let work = stats().since(before).unwrap();
    assert_eq!(
        (work.settlement.group_key_visits, work.settlement.executions),
        (2, 2)
    );
    assert_eq!(loads(), [Some(1), Some(1)]);
    let before = stats();
    edit(&s, vec![WaveOp::SetNote { line: a, note: 8 }]);
    assert_eq!(stats(), before);
    edit(
        &s,
        vec![
            WaveOp::DeleteLine { line: a },
            WaveOp::DeleteLine { line: b },
            WaveOp::DeleteLine { line: c },
        ],
    );
    assert_eq!(loads(), [None, None]);
    assert!(s.pin().unwrap().query(Badges).unwrap().rows().is_empty());
    assert_eq!(
        s.pin()
            .unwrap()
            .output::<InZone>(&worth_query_decl::lowering::GroupRef::<ByZone>::new(
                order,
                (first,)
            ))
            .unwrap(),
        None
    );
    edit(&s, vec![insert_line_op(order, 1)]);
    assert_ne!(zone(&s, 1).unwrap(), first);
    assert_eq!(loads(), [Some(1), None]);
}

#[test]
fn branch_landing_and_reopen_bind_emitted_links_to_local_groups() {
    let disk = RamDisk::new();
    let (order, line_id, zone_id) = {
        let (_home, s) = world(&disk);
        let order = edit(&s, vec![WaveOp::InsertOrder { number: 1 }]).orders[0];
        let branches = s.branches();
        let fork = branches.create("extra").unwrap();
        branches.switch(fork).unwrap();
        let line_id = edit(&s, vec![insert_line_op(order, 1)]).lines[0];
        let remote = zone(&s, 1).unwrap();
        let badge = || {
            s.pin().unwrap().query(Badges).unwrap().rows()[0]
                .id()
                .unwrap()
        };
        let printed = badge();
        let receipt = s
            .act(Run::fresh(Print { badge: printed }))
            .and_then(Acted::executed)
            .unwrap()
            .0;
        branches.switch(worth_query_host::MAIN).unwrap();
        edit(&s, vec![insert_line_op(order, 1)]);
        let local = zone(&s, 1).unwrap();
        let kept = badge();
        assert_ne!(kept, printed);
        assert_ne!(local, remote);
        branches.merge_branch(fork, None, None).unwrap();
        assert_eq!(s.pin().unwrap().row(receipt).unwrap().badge, kept);
        let badge = s.pin().unwrap().row(kept).unwrap();
        assert_eq!((badge.previous, badge.count), (1, 2));
        assert_eq!(units(&s, order, 1), Some(2));
        assert_eq!(zone(&s, 1), Some(local));
        let pin = s.pin().unwrap();
        assert_eq!(
            pin.output::<InZone>(&worth_query_decl::lowering::GroupRef::<ByZone>::new(
                order,
                (local,)
            ))
            .unwrap(),
            Some(2)
        );
        assert_eq!(
            pin.output::<InZone>(&worth_query_decl::lowering::GroupRef::<ByZone>::new(
                order,
                (remote,)
            ))
            .unwrap(),
            None
        );
        (order, line_id, local)
    };
    let (_home, s) = world(&disk);
    assert_eq!(
        s.pin()
            .unwrap()
            .output::<InZone>(&worth_query_decl::lowering::GroupRef::<ByZone>::new(
                order,
                (zone_id,)
            ))
            .unwrap(),
        Some(2)
    );
    edit(&s, vec![WaveOp::DeleteLine { line: line_id }]);
    assert_eq!(units(&s, order, 1), Some(1));
    assert_eq!(
        s.pin()
            .unwrap()
            .output::<InZone>(&worth_query_decl::lowering::GroupRef::<ByZone>::new(
                order,
                (zone_id,)
            ))
            .unwrap(),
        Some(1)
    );
}

#[test]
fn cross_group_targets_see_only_their_own_departing_image() {
    let (_home, s) = world(&RamDisk::new());
    let seeded = edit(
        &s,
        vec![WaveOp::SeedOrderAndCarriers {
            number: 2,
            carriers: vec![4, 7, 7],
        }],
    );
    let (order, a, b) = (seeded.orders[0], seeded.lines[0], seeded.lines[1]);
    let ids = || {
        s.pin()
            .unwrap()
            .query(Manifests)
            .unwrap()
            .rows()
            .iter()
            .map(|r| r.id().unwrap())
            .collect::<Vec<_>>()
    };
    let pair = ids();
    assert_eq!(pair.len(), 2);
    let image = |id: EntityRef<Manifest>| {
        let row = s.pin().unwrap().row(id).unwrap();
        (row.total, row.previous, row.paired)
    };
    assert_eq!(image(pair[0]), (4, 0, pair[1]));
    assert_eq!(image(pair[1]), (7, 0, pair[0]));
    // Exchange all the members, retaining both occupied addresses.
    edit(
        &s,
        vec![WaveOp::SetCarrier {
            line: b,
            carrier: 4,
        }],
    );
    assert_eq!(ids(), pair);
    assert_eq!(image(pair[0]), (7, 4, pair[1]));
    assert_eq!(image(pair[1]), (4, 7, pair[0]));
    let head = s.pin().unwrap().commit();
    let broken = s
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![WaveOp::DeleteLine { line: a }]).unwrap(),
        }))
        .and_then(Acted::executed);
    assert!(
        matches!(broken, Err(ref e) if e.code() == "REL_BROKEN_REFERENCE"),
        "{broken:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    edit(
        &s,
        vec![
            WaveOp::SetOrderNumber { order, number: 1 },
            WaveOp::DeleteLine { line: a },
        ],
    );
    assert_eq!(ids(), [pair[0]]);
    assert_eq!(image(pair[0]), (11, 7, pair[0]));
    assert_eq!(
        s.pin()
            .unwrap()
            .output::<Publish>(&worth_query_decl::lowering::GroupRef::<Loads>::new(
                order,
                (2,)
            ))
            .unwrap(),
        None
    );
    assert!(s.pin().unwrap().get_row(pair[1]).unwrap().is_none());
    edit(&s, vec![insert_line_op(order, 4)]);
    assert_eq!(image(ids()[1]).1, 0, "re-entry has no departed donor");
}

#[test]
fn departing_grants_no_current_value_cycle() {
    use worth_query_decl::{ProgramDecl, WorthProgram};
    #[derive(WorthProducer)]
    #[worth(name="stock.cyclic",subject=Loads,emits(Manifest),
        reads(Manifest::TOTAL),departing(Manifest::TOTAL))]
    struct Cyclic;
    let parts = Dispatch::PARTS.producers(&[
        Units::PRODUCER,
        Issue::PRODUCER,
        Count::PRODUCER,
        InZone::PRODUCER,
        Cyclic::PRODUCER,
    ]);
    let error = ProgramDecl::assemble("stock.dispatching", 1, &parts)
        .err()
        .unwrap();
    assert!(error.to_string().contains("cycle"), "{error}");
}
