//! Mobile storage zones, including mounts to a fixed support or to world.
use super::{config, principal, OWNER};
use worth_query_decl::{
    worth_program, BranchAuthorization, ComponentRef, EntityRef, RebacPolicy, WorthAction,
    WorthComponents, WorthKey, WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery,
    WorthSchema,
};
use worth_query_host::{
    Acted, Draft, Error, Home, NamePlan, NameSelection, RamDisk, RamMedia, ResolvedName, Run,
    Session, SnapshotRead, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "stock.depot")]
pub struct Depot {
    pub number: u64,
}

#[derive(WorthSchema)]
#[worth(entity="stock.bin",disclosed_with=Depot)]
pub struct Bin {
    pub depot: EntityRef<Depot>,
    pub grounded: bool,
    pub number: u64,
}

#[derive(WorthSchema)]
#[worth(relation="stock.lane",from=Bin,to=Bin,same_partition,on_delete=detach)]
pub struct TransferLane;

#[derive(WorthSchema)]
#[worth(entity="stock.mount",disclosed_with=Depot)]
pub struct Mount {
    pub depot: EntityRef<Depot>,
    #[worth(weak_ref = "a bin may be removed before the mount")]
    pub a: Option<EntityRef<Bin>>,
    #[worth(weak_ref = "a bin may be removed before the mount")]
    pub b: Option<EntityRef<Bin>>,
    pub active: bool,
}

#[derive(WorthComponents)]
#[worth(components="stock.zone",of=Bin,joined_by(TransferLane))]
pub struct Zone;

#[derive(WorthComponents)]
#[worth(components="stock.island",of=Bin,prescribed=Bin::GROUNDED,
        joined_by(TransferLane,Mount(Mount::A,Mount::B,Mount::ACTIVE)))]
pub struct Island;

#[derive(WorthComponents)]
#[worth(components="stock.zone",of=Bin,prescribed=Bin::GROUNDED,joined_by(TransferLane))]
struct Unregistered;

#[derive(WorthAction)]
#[worth(action = "stock.arrange", writes(Depot, Bin, TransferLane, Mount))]
pub struct Arrange {}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(key = "stock.bin_key", version = 1)]
pub struct BinKey(pub EntityRef<Bin>, pub bool);

#[derive(WorthSchema)]
#[worth(entity="stock.tag",disclosed_with=Depot,via=depot,local_key=BinKey)]
pub struct Tag {
    pub depot: EntityRef<Depot>,
    pub number: u64,
    pub size: u64,
    pub sign: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "stock.tag_role")]
#[repr(u16)]
pub enum Role {
    Copy = 1,
}

#[derive(WorthNamingScheme)]
#[worth(scheme="stock.tag_names",entity=Tag,role=Role)]
pub struct TagNames;

#[derive(WorthQuery)]
#[worth(query="stock.tags",from=Tag,public,order_by(number))]
pub struct Tags;

#[derive(WorthProducer)]
#[worth(producer="stock.cover",subject=Zone,reads(Bin::NUMBER),emits(Tag),output=u64)]
pub struct ZoneCover;

#[derive(WorthProducer)]
#[worth(producer="stock.size",subject=Island,output=u64)]
pub struct Size;

worth_program! {
    pub struct Storage;
    name:"stock.storage",entities:[Depot,Bin,Mount,Tag],relations:[TransferLane],actions:[Arrange],
    producers:[ZoneCover,Size],queries:[Tags],naming:[TagNames],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

type Store = Session<Storage>;
type Id = EntityRef<Bin>;
fn open(disk: &RamDisk) -> Home<Storage> {
    Home::<Storage>::builder(RamMedia::new(disk), config())
        .produce_rows::<ZoneCover>(|reads, zone, rows| {
            let members = reads.members(&zone)?;
            assert_eq!(members.first(), Some(&zone.label()));
            assert!(members.windows(2).all(|w| w[0] < w[1]));
            let size = members.len() as u64;
            // A zone sign belongs to the label. Each bin also has an
            // individual tag that follows it across changes of label.
            for (member, sign) in members
                .into_iter()
                .map(|id| (id, false))
                .chain([(zone.label(), true)])
            {
                let number = reads.field(member, Bin::NUMBER)?;
                let tag = rows.put(BinKey(member, sign), NewTag { number, size, sign })?;
                rows.name(tag, NamePlan::birth::<TagNames>(&BinKey(member, sign)))?;
            }
            Ok(size)
        })
        .produce::<Size>(|reads, island| Ok(reads.members(&island)?.len() as u64))
        .open()
        .unwrap()
        .0
}

fn world(disk: &RamDisk) -> (Home<Storage>, Store) {
    let home = open(disk);
    let s = home.session(principal(&home, "picker", OWNER)).unwrap();
    (home, s)
}

fn edit<T>(s: &Store, f: impl FnMut(&mut Draft<'_, Storage, Arrange>) -> Result<T, Error>) -> T {
    s.act::<Arrange, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn chain(s: &Store, n: u64, ring: bool) -> Vec<Id> {
    edit(s, |d| {
        let depot = d.insert(Depot { number: 1 })?;
        let mut ids = (0..n)
            .map(|number| {
                d.insert(Bin {
                    depot,
                    number,
                    grounded: false,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        ids.sort();
        for pair in ids.windows(2) {
            d.relate::<TransferLane>(pair[0], pair[1])?;
        }
        if ring {
            d.relate::<TransferLane>(*ids.last().unwrap(), ids[0])?;
        }
        Ok(ids)
    })
}

fn check(s: &Store, bins: &[Id]) -> ComponentRef<Zone> {
    let pin = s.pin().unwrap();
    let zone = pin.component_of::<Zone>(bins[0]).unwrap().unwrap();
    assert_eq!(zone.label(), *bins.iter().min().unwrap());
    for &id in bins {
        assert_eq!(pin.component_of::<Zone>(id).unwrap(), Some(zone));
    }
    assert_eq!(
        pin.produced::<ZoneCover>(&zone).unwrap(),
        Some(bins.len() as u64)
    );
    zone
}

#[test]
fn split_zone_labels_and_answers_survive_cold_reopen() {
    let disk = RamDisk::new();
    let (home, s) = world(&disk);
    let bins = chain(&s, 5, false);
    edit(&s, |d| d.unrelate::<TransferLane>(bins[1], bins[2]));
    let (left, right) = bins.split_at(2);
    let labels = (check(&s, left), check(&s, right));
    let who = s.principal();
    drop(s);
    home.close().unwrap();
    drop(home);
    disk.crash();
    let home = open(&disk);
    let s = home.session(who).unwrap();
    assert_eq!((check(&s, left), check(&s, right)), labels);
    let pin = s.pin().unwrap();
    let observed: Vec<_> = bins
        .iter()
        .map(|&id| {
            let label = pin.component_of::<Zone>(id).unwrap().unwrap().label();
            u64::try_from(bins.binary_search(&label).unwrap() + 1).unwrap()
        })
        .collect();
    let model =
        include_str!("../../../../../proofs/lean/composition/asked_answers/AskedAnswers.lean");
    use crate::suite::lean_vectors::{definition, numbers};
    assert_eq!(observed, numbers(definition(model, "zoneVector")));
}

#[test]
fn redundant_ring_cut_then_split_rejoin_and_atomic_replacement() {
    let (home, s) = world(&RamDisk::new());
    let ids = chain(&s, 6, true);
    let old = s.pin().unwrap();
    assert!(matches!(
        old.component_of::<Unregistered>(ids[0]),
        Err(Error::Undeclared { .. })
    ));
    let whole = check(&s, &ids);
    let stats = || {
        home.diagnostics()
            .settlement_stats::<ZoneCover>(None)
            .unwrap()
    };
    let before = stats();
    edit(&s, |d| d.unrelate::<TransferLane>(ids[5], ids[0]));
    let work = stats().since(before).unwrap();
    assert_eq!(
        (
            work.settlement.component_splits,
            work.settlement.executions,
            work.settlement.component_visits
        ),
        (0, 0, 6)
    );
    assert_eq!(check(&s, &ids), whole);
    edit(&s, |d| d.unrelate::<TransferLane>(ids[2], ids[3]));
    assert_eq!(
        stats().since(before).unwrap().settlement.component_splits,
        1
    );
    check(&s, &ids[..3]);
    let lost = check(&s, &ids[3..]);
    assert_eq!(old.component_of::<Zone>(ids[5]).unwrap(), Some(whole));
    edit(&s, |d| d.relate::<TransferLane>(ids[2], ids[3]));
    assert_eq!(stats().since(before).unwrap().settlement.component_joins, 1);
    assert_eq!(s.pin().unwrap().produced::<ZoneCover>(&lost).unwrap(), None);
    check(&s, &ids);
    let before = stats();
    edit(&s, |d| {
        d.unrelate::<TransferLane>(ids[2], ids[3])?;
        d.relate::<TransferLane>(ids[5], ids[0])
    });
    assert_eq!(check(&s, &ids), whole);
    let work = stats().since(before).unwrap();
    assert_eq!(
        (
            work.settlement.executions,
            work.settlement.component_splits,
            work.settlement.component_joins
        ),
        (0, 0, 0)
    );
}

#[test]
fn opposite_branch_cuts_split_only_on_merge() {
    let disk = RamDisk::new();
    let ids = {
        let (_home, s) = world(&disk);
        let ids = chain(&s, 6, true);
        let branches = s.branches();
        let fork = branches.create("south").unwrap();
        branches.switch(fork).unwrap();
        edit(&s, |d| d.unrelate::<TransferLane>(ids[2], ids[3]));
        check(&s, &ids);
        branches.switch(MAIN).unwrap();
        edit(&s, |d| d.unrelate::<TransferLane>(ids[5], ids[0]));
        check(&s, &ids);
        branches.merge_branch(fork, None, None).unwrap();
        check(&s, &ids[..3]);
        check(&s, &ids[3..]);
        ids
    };
    let (_home, s) = world(&disk);
    check(&s, &ids[3..]);
    edit(&s, |d| d.relate::<TransferLane>(ids[5], ids[0]));
    check(&s, &ids);
}

#[test]
fn grounded_and_world_mounts_never_bridge_mobile_covers() {
    let disk = RamDisk::new();
    let (bins, bridge) = {
        let (_home, s) = world(&disk);
        edit(&s, |d| {
            let depot = d.insert(Depot { number: 1 })?;
            let bins = (0..5)
                .map(|number| {
                    d.insert(Bin {
                        depot,
                        number,
                        grounded: number == 0,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            for i in [1, 3] {
                d.relate::<TransferLane>(bins[i], bins[i + 1])?;
                for b in [None, Some(bins[0])] {
                    d.insert(Mount {
                        depot,
                        a: Some(bins[i]),
                        b,
                        active: true,
                    })?;
                }
            }
            let bridge = d.insert(Mount {
                depot,
                a: Some(bins[2]),
                b: Some(bins[3]),
                active: false,
            })?;
            Ok((bins, bridge))
        })
    };
    let (_home, s) = world(&disk);
    let island = |i: usize| s.pin().unwrap().component_of::<Island>(bins[i]).unwrap();
    let size = |i| {
        s.pin()
            .unwrap()
            .produced::<Size>(&island(i).unwrap())
            .unwrap()
            .unwrap()
    };
    assert_eq!(island(0), None);
    assert_ne!(island(1), island(3));
    assert_eq!((size(1), size(4)), (2, 2));
    edit(&s, |d| d.set(bins[0], Bin::GROUNDED, false));
    assert_eq!(size(4), 5);
    edit(&s, |d| d.set(bins[0], Bin::GROUNDED, true));
    assert_eq!(size(4), 2);
    edit(&s, |d| d.set(bridge, Mount::ACTIVE, true));
    assert_eq!(size(4), 4);
    edit(&s, |d| {
        d.set(bridge, Mount::B, Some(bins[4]))?;
        d.delete(bins[4])
    });
    assert_eq!(island(4), None);
    assert_eq!((size(1), size(3)), (2, 1));
}

#[test]
fn reverting_a_bin_deletion_reconnects_its_unchanged_weak_mount() {
    let (_home, s) = world(&RamDisk::new());
    let (x, y) = edit(&s, |d| {
        let depot = d.insert(Depot { number: 1 })?;
        let bin = |number| Bin {
            depot,
            number,
            grounded: false,
        };
        let x = d.insert(bin(1))?;
        let y = d.insert(bin(2))?;
        d.insert(Mount {
            depot,
            a: Some(x),
            b: Some(y),
            active: true,
        })?;
        Ok((x, y))
    });
    let check_pair = || {
        let pin = s.pin().unwrap();
        let island = pin.component_of::<Island>(x).unwrap().unwrap();
        assert_eq!(pin.component_of::<Island>(y).unwrap(), Some(island));
        assert_eq!(pin.produced::<Size>(&island).unwrap(), Some(2));
    };
    check_pair();
    edit(&s, |d| d.delete(x));
    let deleted = s.pin().unwrap();
    assert_eq!(deleted.component_of::<Island>(x).unwrap(), None);
    let alone = deleted.component_of::<Island>(y).unwrap().unwrap();
    assert_eq!(deleted.produced::<Size>(&alone).unwrap(), Some(1));
    s.branches().revert_commit(deleted.commit()).unwrap();
    check_pair();
}

#[test]
fn a_link_cannot_join_bins_of_another_owner() {
    let (_home, s) = world(&RamDisk::new());
    let a = chain(&s, 1, false)[0];
    let b = chain(&s, 1, false)[0];
    let depot = check(&s, &[a]).owner();
    let result = s
        .act::<Arrange, _>(Run::Fresh, s.principal(), None, |d| {
            d.insert(Mount {
                depot,
                a: Some(a),
                b: Some(b),
                active: true,
            })
        })
        .and_then(Acted::executed);
    assert!(matches!(result, Err(Error::Relational(_))));
    let pin = s.pin().unwrap();
    for id in [a, b] {
        let island = pin.component_of::<Island>(id).unwrap().unwrap();
        assert_eq!(pin.produced::<Size>(&island).unwrap(), Some(1));
    }
}

#[test]
fn component_group_lifecycle() {
    let (_home, s) = world(&RamDisk::new());
    let ids = chain(&s, 4, false);
    edit(&s, |d| d.unrelate::<TransferLane>(ids[1], ids[2]));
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
            0 => edit(&s, |d| d.relate::<TransferLane>(ids[1], ids[2])),
            1 => edit(&s, |d| d.delete(ids[0])),
            _ => edit(&s, |d| {
                for &id in &ids[1..] {
                    d.delete(id)?;
                }
                Ok(())
            }),
        }
        let head = s.pin().unwrap();
        assert_eq!(head.produced::<ZoneCover>(&lost).unwrap(), None);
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
                assert!(head.get(tag).unwrap().is_none());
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
        "../../../../../proofs/lean/composition/grouped_settlement/GroupedSettlement.lean"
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

worth_program! {
    pub struct Yard;
    name:"stock.yard",entities:[Depot,Bin,Mount],relations:[TransferLane],actions:[Arrange],producers:[Size],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_restored_checkpoint_preserves_mobile_islands_and_world_mounts() {
    use super::super::directory_open::in_directory;
    use super::super::fixture::{clock, HOME};
    use worth_query_host::{
        BackupArchive, BackupRequest, CursorKey, HomeConfig, HomeId, RecoveryLimits,
    };

    in_directory("mounted-island", |path| {
        let builder = |config| {
            Home::<Yard>::builder(RamMedia::new(&RamDisk::new()), config)
                .produce::<Size>(|r, c| Ok(r.members(&c)?.len() as u64))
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
        let (x, y) = s
            .act::<Arrange, _>(Run::Fresh, picker, None, |d| {
                let depot = d.insert(Depot { number: 1 })?;
                let bin = |number| Bin {
                    depot,
                    number,
                    grounded: false,
                };
                let x = d.insert(bin(1))?;
                let y = d.insert(bin(2))?;
                for a in [Some(x), None] {
                    for b in [Some(y), None] {
                        d.insert(Mount {
                            depot,
                            a,
                            b,
                            active: true,
                        })?;
                    }
                }
                Ok((x, y))
            })
            .and_then(Acted::executed)
            .unwrap()
            .0;
        let before = s.pin().unwrap();
        let island = before.component_of::<Island>(x).unwrap().unwrap();
        assert_eq!(before.component_of::<Island>(y).unwrap(), Some(island));
        assert_eq!(before.produced::<Size>(&island).unwrap(), Some(2));

        let mut archive = BackupArchive::create(path).unwrap();
        let receipt = home.backup(&mut archive, request).unwrap();
        let base = archive.verify(receipt.id, request.limits).unwrap();
        let inspection = base.inspect(&release, request.limits);
        let child = HomeConfig::new(
            HomeId::from_bytes([5; 16]),
            clock(),
            CursorKey::new([9; 32]),
        );
        let (restored, _) = builder(child)
            .recovery_source(HOME, request.deployment)
            .restore_isolated(base)
            .unwrap_or_else(|e| {
                panic!("restore failed with {e:?}, inspection returned {inspection:?}")
            });
        assert_eq!(inspection.unwrap().cut, receipt.cut);
        let after = restored.inspect(picker).unwrap();
        for bin in [x, y] {
            assert_eq!(after.component_of::<Island>(bin).unwrap(), Some(island));
        }
        assert_eq!(after.produced::<Size>(&island).unwrap(), Some(2));
    });
}

#[test]
fn cutting_one_of_a_hundred_zones_visits_exactly_its_fifty_members() {
    let home = Home::<Yard>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Size>(|r, c| Ok(r.members(&c)?.len() as u64))
        .open()
        .unwrap()
        .0;
    let s = home.session(principal(&home, "picker", OWNER)).unwrap();
    let ids = s
        .act::<Arrange, _>(Run::Fresh, s.principal(), None, |d| {
            let depot = d.insert(Depot { number: 1 })?;
            let ids = (0..5000)
                .map(|number| {
                    d.insert(Bin {
                        depot,
                        number,
                        grounded: false,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            for group in ids.as_chunks::<50>().0 {
                for pair in group.windows(2) {
                    d.relate::<TransferLane>(pair[0], pair[1])?;
                }
            }
            Ok(ids)
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let stats = |id| home.diagnostics().settlement_stats::<Size>(id).unwrap();
    for &id in &ids {
        assert_eq!(stats(Some(id.id())).settlement.component_visits, 0);
    }
    let before = stats(None);
    s.act::<Arrange, _>(Run::Fresh, s.principal(), None, |d| {
        d.unrelate::<TransferLane>(ids[2524], ids[2525])
    })
    .and_then(Acted::executed)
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
