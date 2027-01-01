use super::*;

#[test]
fn reverting_a_bin_deletion_reconnects_its_unchanged_weak_mount() {
    let (_home, s) = world(&RamDisk::new());
    let seeded = edit(&s, vec![ZoneOp::SeedPairWithMount]);
    let (x, y) = (seeded.bins[0], seeded.bins[1]);
    let check_pair = || {
        let pin = s.pin().unwrap();
        let island = pin.component_of::<Island>(x).unwrap().unwrap();
        assert_eq!(pin.component_of::<Island>(y).unwrap(), Some(island));
        assert_eq!(pin.output::<Size>(&island).unwrap(), Some(2));
    };
    check_pair();
    edit(&s, vec![ZoneOp::DeleteBin { bin: x }]);
    let deleted = s.pin().unwrap();
    assert_eq!(deleted.component_of::<Island>(x).unwrap(), None);
    let alone = deleted.component_of::<Island>(y).unwrap().unwrap();
    assert_eq!(deleted.output::<Size>(&alone).unwrap(), Some(1));
    s.branches().revert_commit(deleted.commit()).unwrap();
    check_pair();
}

#[test]
fn a_link_cannot_join_bins_of_another_owner() {
    let (_home, s) = world(&RamDisk::new());
    let a = chain(&s, 1, false)[0];
    let b = chain(&s, 1, false)[0];
    let depot = check(&s, &[a]).owner();
    let result = s.act(Arrange {
        ops: worth_query_decl::BoundedVec::new(vec![ZoneOp::InsertMount {
            depot,
            a: Some(a),
            b: Some(b),
            active: true,
        }])
        .unwrap(),
    });
    assert!(matches!(result, Err(ref e) if e.code().starts_with("REL_")));
    let pin = s.pin().unwrap();
    for id in [a, b] {
        let island = pin.component_of::<Island>(id).unwrap().unwrap();
        assert_eq!(pin.output::<Size>(&island).unwrap(), Some(1));
    }
}

#[test]
fn component_group_lifecycle() {
    let (_home, s) = world(&RamDisk::new());
    let ids = chain(&s, 4, false);
    edit(
        &s,
        vec![ZoneOp::UnrelateLane {
            from: ids[1],
            to: ids[2],
        }],
    );
    let mut actual = Vec::new();
    for step in 0..3 {
        let old = s.pin().unwrap();
        let lost = old
            .component_of::<Zone>(if step == 0 { ids[2] } else { ids[step - 1] })
            .unwrap()
            .unwrap();
        let prior = old
            .query(Tags)
            .unwrap()
            .rows()
            .iter()
            .map(|row| {
                let tag = row.id().unwrap();
                let value = old.row(tag).unwrap();
                (
                    tag,
                    value.number,
                    value.sign,
                    old.name_of(tag.id()).unwrap().unwrap(),
                )
            })
            .collect::<Vec<_>>();
        match step {
            0 => {
                edit(
                    &s,
                    vec![ZoneOp::RelateLane {
                        from: ids[1],
                        to: ids[2],
                    }],
                );
            }
            1 => {
                edit(&s, vec![ZoneOp::DeleteBin { bin: ids[0] }]);
            }
            _ => {
                edit(
                    &s,
                    ids[1..]
                        .iter()
                        .map(|&bin| ZoneOp::DeleteBin { bin })
                        .collect(),
                );
            }
        }
        let head = s.pin().unwrap();
        assert_eq!(head.output::<ZoneCover>(&lost).unwrap(), None);
        let survivors = match step {
            0 => &ids[..],
            1 => &ids[1..],
            _ => &ids[4..],
        };
        if !survivors.is_empty() {
            check(&s, survivors);
        }
        let mut retained = 0;
        let mut retired = 0;
        for (tag, number, sign, name) in prior {
            let kept = survivors
                .iter()
                .any(|&id| old.row(id).unwrap().number == number && (!sign || id == survivors[0]));
            let resolution = head.resolve_name(name, NameSelection::Exact).unwrap();
            if kept {
                let ResolvedName::Exact(live) = resolution else {
                    panic!("lost a surviving name")
                };
                let live = EntityRef::<Tag>::new(live).unwrap();
                let row = head.row(live).unwrap();
                assert_eq!(
                    (row.number, row.sign, row.size),
                    (number, sign, survivors.len() as u64)
                );
                assert_eq!(head.name_of(live.id()).unwrap(), Some(name));
                retained += 1;
            } else {
                assert!(head.get_row(tag).unwrap().is_none());
                assert!(matches!(resolution, ResolvedName::Retired { .. }));
                retired += 1;
            }
        }
        actual.extend([
            head.query(Tags).unwrap().rows().len() as u64,
            retained,
            retired,
        ]);
    }
    let model = include_str!(
        "../../../../../../proofs/lean/composition/grouped_settlement/GroupedSettlement.lean"
    );
    let vector = model
        .split_once("def component_vector ")
        .unwrap()
        .1
        .split_once(":=")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    let expected = vector
        .split(|c: char| !c.is_ascii_digit())
        .filter(|v| !v.is_empty())
        .map(|n| n.parse::<u64>().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);
}

#[test]
fn a_restored_checkpoint_preserves_mobile_islands_and_world_mounts() {
    use super::super::super::directory_open::in_directory;
    use super::super::super::fixture::{clock, HOME};
    use worth_query_host::HomeId;
    use worth_query_open::{CursorKey, HomeConfig, RecoveryLimits};
    use worth_query_ops::{BackupArchive, BackupRequest};

    in_directory("mounted-island", |path| {
        let builder = |config| {
            worth_query_open::HomeBuilder::<Yard>::new(RamMedia::new(&RamDisk::new()), config)
                .bind_producer::<Size>(|r, c| Ok(r.members(&c)?.len() as u64))
        };
        let request = BackupRequest {
            attempt: [3; 32],
            deployment: [1; 32],
            limits: RecoveryLimits::default(),
        };
        let source = builder(config());
        let release = source.installed_release(request.deployment).unwrap();
        let (home, _) = source.open().unwrap();
        let picker = principal(&home, "picker", OWNER);
        let s = home.session(picker).unwrap();
        let seeded = s
            .act(Arrange {
                ops: worth_query_decl::BoundedVec::new(vec![ZoneOp::SeedWorldMountsPair]).unwrap(),
            })
            .unwrap();
        let (x, y) = (seeded.bins[0], seeded.bins[1]);
        let before = s.pin().unwrap();
        let island = before.component_of::<Island>(x).unwrap().unwrap();
        assert_eq!(before.component_of::<Island>(y).unwrap(), Some(island));
        assert_eq!(before.output::<Size>(&island).unwrap(), Some(2));

        let mut archive = BackupArchive::create(path).unwrap();
        let receipt = worth_query_ops::OpsHome::new(&home)
            .backup(&mut archive, request)
            .unwrap();
        let base = archive.verify(receipt.id, request.limits).unwrap();
        let inspection = base.inspect(&release, request.limits);
        let child = HomeConfig::new(
            HomeId::from_bytes([5; 16]),
            clock(),
            CursorKey::new([9; 32]),
        );
        let (restored, _) = builder(child)
            .recovery_source(worth_query_open::RecoveryOptions::new(
                HOME,
                request.deployment,
            ))
            .restore_isolated(base)
            .unwrap_or_else(|e| {
                panic!("restore failed with {e:?}, inspection returned {inspection:?}")
            });
        assert_eq!(inspection.unwrap().cut, receipt.cut);
        let after = restored.inspect(picker).unwrap();
        for bin in [x, y] {
            assert_eq!(after.component_of::<Island>(bin).unwrap(), Some(island));
        }
        assert_eq!(after.output::<Size>(&island).unwrap(), Some(2));
    });
}

#[test]
fn cutting_one_of_a_hundred_zones_visits_exactly_its_fifty_members() {
    let home = worth_query_open::HomeBuilder::<Yard>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_producer::<Size>(|r, c| Ok(r.members(&c)?.len() as u64))
        .open()
        .unwrap()
        .0;
    let s = home.session(principal(&home, "picker", OWNER)).unwrap();
    let ids = s
        .act(Arrange {
            ops: worth_query_decl::BoundedVec::new(vec![ZoneOp::SeedGroupedChains {
                count: 5000,
                group_size: 50,
            }])
            .unwrap(),
        })
        .unwrap()
        .bins;
    let stats = |id| {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .settlement_stats::<Size>(id)
            .unwrap()
    };
    for &id in &ids {
        assert_eq!(stats(Some(id.id())).settlement.component_visits, 0);
    }
    let before = stats(None);
    s.act(Arrange {
        ops: worth_query_decl::BoundedVec::new(vec![ZoneOp::UnrelateLane {
            from: ids[2524],
            to: ids[2525],
        }])
        .unwrap(),
    })
    .unwrap();
    let work = stats(None).since(before).unwrap();
    assert_eq!(
        (
            work.settlement.component_visits,
            work.settlement.component_splits,
            work.settlement.executions
        ),
        (50, 1, 2)
    );
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(
            stats(Some(id.id())).settlement.component_visits,
            u64::from((2500..2550).contains(&i))
        );
    }
}

#[test]
fn mount_a_cannot_disclose_or_reserve_another_depots_bin() {
    check_mount_endpoint(true);
}

#[test]
fn mount_b_cannot_disclose_or_reserve_another_depots_bin() {
    check_mount_endpoint(false);
}

fn check_mount_endpoint(foreign_at_a: bool) {
    use crate::suite::fixture::{EDITOR, VIEWER};
    use worth_query_decl::{lowering::WorthEntity, BoundedVec, Rights};
    use worth_query_host::{Grant, GrantTarget};

    let attempt = |present| {
        let home =
            worth_query_open::HomeBuilder::<Yard>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_producer::<Size>(|r, c| Ok(r.members(&c)?.len() as u64))
                .open()
                .unwrap()
                .0;
        let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
        let arrange = |op| Arrange {
            ops: BoundedVec::new(vec![op]).unwrap(),
        };
        let seed = || {
            let bin = owner
                .act(arrange(ZoneOp::Chain {
                    count: 1,
                    ring: false,
                }))
                .unwrap()
                .bins[0];
            let island = owner
                .pin()
                .unwrap()
                .component_of::<Island>(bin)
                .unwrap()
                .unwrap();
            (island.owner(), bin)
        };
        let (depot, local) = seed();
        let (other, _) = seed();
        let key = TextKey::new("receiving").encode_key().unwrap();
        let target = Id::new(worth_relational::class_child_id(
            Bin::ENTITY.table(),
            other.id(),
            key.as_bytes(),
        ))
        .unwrap();
        let insert = || {
            owner
                .act(arrange(ZoneOp::ReceivingBin { depot: other }))
                .map(|out| out.bins[0])
        };
        if present {
            assert_eq!(insert().unwrap(), target);
        }
        let who = principal(&home, "supplier", EDITOR);
        let deny = Grant::deny(
            worth_query_host::grant_named(b"other depot"),
            who,
            Rights::of(VIEWER),
            GrantTarget::Entity(other.id()),
        );
        home.govern(|tx| tx.grant(&deny)).unwrap();
        let supplier = home.session(who).unwrap();
        let before = supplier.pin().unwrap();
        assert!(before.exists(local).unwrap());
        assert!(!before.exists(target).unwrap());
        let (a, b) = if foreign_at_a {
            (target, local)
        } else {
            (local, target)
        };
        let result = supplier.act(arrange(ZoneOp::InsertMount {
            depot,
            a: Some(a),
            b: Some(b),
            active: true,
        }));
        let unchanged = supplier.pin().unwrap().commit() == before.commit();
        let later = (!present).then(insert);
        (result, unchanged, later, target)
    };
    let (hidden, hidden_unchanged, _, _) = attempt(true);
    let (unborn, unborn_unchanged, later, target) = attempt(false);
    assert!(
        hidden_unchanged && unborn_unchanged,
        "hidden {hidden:?}, unborn {unborn:?}, subsequent insert {later:?}"
    );
    let hidden = hidden.unwrap_err();
    let unborn = unborn.unwrap_err();
    assert_eq!(hidden.code(), "HOST_NOT_FOUND");
    assert_eq!(unborn.code(), "HOST_NOT_FOUND");
    assert_eq!(hidden.external_refusal(), unborn.external_refusal());
    assert_eq!(later.unwrap().unwrap(), target);
}
