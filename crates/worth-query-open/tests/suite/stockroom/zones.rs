//! Mobile storage zones, including mounts to a fixed support or to world.
use super::{config, principal, OWNER};
use worth_query_decl::lowering::ComponentRef;
use worth_query_decl::{
    advanced_naming::WorthNameRole, advanced_naming::WorthNamingScheme, worth_program,
    BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthBinaryValue, WorthComponents,
    WorthEntity, WorthKey, WorthProducer,
};
use worth_query_host::{
    Draft, Error, Home, InstalledAction, NameSelection, ResolvedName, Session, MAIN,
};
use worth_query_open::{advanced_naming::NamePlan, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "stock.depot")]
pub struct Depot {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name="stock.bin",disclosed_with=Depot)]
pub struct Bin {
    pub depot: EntityRef<Depot>,
    pub grounded: bool,
    pub number: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.lane",from=Bin,to=Bin,same_partition,on_delete=detach)]
pub struct TransferLane;

#[derive(WorthEntity)]
#[worth(name="stock.mount",disclosed_with=Depot)]
pub struct Mount {
    pub depot: EntityRef<Depot>,
    #[worth(weak_ref = "a bin may be removed before the mount")]
    pub a: Option<EntityRef<Bin>>,
    #[worth(weak_ref = "a bin may be removed before the mount")]
    pub b: Option<EntityRef<Bin>>,
    pub active: bool,
}

#[derive(WorthComponents)]
#[worth(name="stock.zone",of=Bin,joined_by(TransferLane))]
pub struct Zone;

#[derive(WorthComponents)]
#[worth(name="stock.island",of=Bin,prescribed=Bin::GROUNDED,
        joined_by(TransferLane,Mount(Mount::A,Mount::B,Mount::ACTIVE)))]
pub struct Island;

#[derive(WorthComponents)]
#[worth(name="stock.zone",of=Bin,prescribed=Bin::GROUNDED,joined_by(TransferLane))]
struct Unregistered;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "stock.zone_op")]
#[repr(u8)]
pub enum ZoneOp {
    Chain {
        count: u64,
        ring: bool,
    } = 1,
    UnrelateLane {
        from: Id,
        to: Id,
    } = 2,
    RelateLane {
        from: Id,
        to: Id,
    } = 3,
    SeedGroundedAndMounts = 4,
    SetGrounded {
        bin: Id,
        grounded: bool,
    } = 5,
    SetMountActive {
        mount: EntityRef<Mount>,
        active: bool,
    } = 6,
    SetMountB {
        mount: EntityRef<Mount>,
        b: Option<Id>,
    } = 7,
    DeleteBin {
        bin: Id,
    } = 8,
    SeedPairWithMount = 9,
    InsertMount {
        depot: EntityRef<Depot>,
        a: Option<Id>,
        b: Option<Id>,
        active: bool,
    } = 10,
    SeedWorldMountsPair = 11,
    SeedGroupedChains {
        count: u64,
        group_size: u64,
    } = 12,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.zone_out",version=1,life=owner)]
pub struct ZoneOut {
    pub bins: worth_query_decl::BoundedVec<Id, 5000>,
    pub mounts: worth_query_decl::BoundedVec<EntityRef<Mount>, 4096>,
}

#[derive(WorthAction)]
#[worth(name = "stock.arrange", writes(Depot, Bin, TransferLane, Mount))]
pub struct Arrange {
    pub ops: worth_query_decl::BoundedVec<ZoneOp, 4096>,
}

impl<P: worth_query_decl::lowering::ProgramScope> InstalledAction<P> for Arrange
where
    P: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Depot>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Bin>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Mount>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Relation, TransferLane>,
{
    type Made = ZoneOut;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = ZoneOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                ZoneOp::Chain { count, ring } => {
                    let depot = d.insert(Depot { number: 1 })?;
                    let mut ids = (0..count)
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
                    out.bins.try_extend(ids)?;
                }
                ZoneOp::UnrelateLane { from, to } => d.unrelate::<TransferLane>(from, to)?,
                ZoneOp::RelateLane { from, to } => d.relate::<TransferLane>(from, to)?,
                ZoneOp::SeedGroundedAndMounts => {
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
                    out.bins.try_extend(bins)?;
                    out.mounts.try_push(bridge)?;
                }
                ZoneOp::SetGrounded { bin, grounded } => d.set(bin, Bin::GROUNDED, grounded)?,
                ZoneOp::SetMountActive { mount, active } => d.set(mount, Mount::ACTIVE, active)?,
                ZoneOp::SetMountB { mount, b } => d.set(mount, Mount::B, b)?,
                ZoneOp::DeleteBin { bin } => d.delete(bin)?,
                ZoneOp::SeedPairWithMount => {
                    let depot = d.insert(Depot { number: 1 })?;
                    let bin = |number| Bin {
                        depot,
                        number,
                        grounded: false,
                    };
                    let x = d.insert(bin(1))?;
                    let y = d.insert(bin(2))?;
                    let mount = d.insert(Mount {
                        depot,
                        a: Some(x),
                        b: Some(y),
                        active: true,
                    })?;
                    out.bins.try_extend([x, y])?;
                    out.mounts.try_push(mount)?;
                }
                ZoneOp::InsertMount {
                    depot,
                    a,
                    b,
                    active,
                } => out.mounts.try_push(d.insert(Mount {
                    depot,
                    a,
                    b,
                    active,
                })?)?,
                ZoneOp::SeedWorldMountsPair => {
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
                    out.bins.try_extend([x, y])?;
                }
                ZoneOp::SeedGroupedChains { count, group_size } => {
                    let depot = d.insert(Depot { number: 1 })?;
                    let ids = (0..count)
                        .map(|number| {
                            d.insert(Bin {
                                depot,
                                number,
                                grounded: false,
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    for group in ids.chunks(group_size as usize) {
                        for pair in group.windows(2) {
                            d.relate::<TransferLane>(pair[0], pair[1])?;
                        }
                    }
                    out.bins.try_extend(ids)?;
                }
            }
        }
        Ok(out)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "stock.bin_key", version = 1)]
pub struct BinKey(pub EntityRef<Bin>, pub bool);

#[derive(WorthEntity)]
#[worth(name="stock.tag",disclosed_with=Depot,via=depot,local_key=BinKey)]
pub struct Tag {
    pub depot: EntityRef<Depot>,
    pub number: u64,
    pub size: u64,
    pub sign: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "stock.tag_role")]
#[repr(u16)]
pub enum Role {
    Copy = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name="stock.tag_names",entity=Tag,role=Role)]
pub struct TagNames;

#[worth_query_decl::listing(name="stock.tags",from=Tag,public,order_by(number))]
pub struct Tags;

#[derive(WorthProducer)]
#[worth(name="stock.cover",subject=Zone,reads(Bin::NUMBER),emits(Tag),output=u64)]
pub struct ZoneCover;

#[derive(WorthProducer)]
#[worth(name="stock.size",subject=Island,output=u64)]
pub struct Size;

worth_program! {
    pub struct Storage;
    name:"stock.storage",


    declare: [Depot,Bin,Mount,Tag, ZoneCover,Size, Arrange, TagNames, Tags, TransferLane],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

type Store = Session<Storage>;
type Id = EntityRef<Bin>;
fn open(disk: &RamDisk) -> Home<Storage> {
    worth_query_open::HomeBuilder::<Storage>::new(RamMedia::new(disk), config())
        .bind_row_producer::<ZoneCover>(|reads, zone, rows| {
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
                let number = reads.read_field(member, Bin::NUMBER)?;
                let tag = rows.put(BinKey(member, sign), NewTag { number, size, sign })?;
                rows.name(tag, NamePlan::birth::<TagNames>(&BinKey(member, sign)))?;
            }
            Ok(size)
        })
        .bind_producer::<Size>(|reads, island| Ok(reads.members(&island)?.len() as u64))
        .open()
        .unwrap()
        .0
}

fn world(disk: &RamDisk) -> (Home<Storage>, Store) {
    let home = open(disk);
    let s = home.session(principal(&home, "picker", OWNER)).unwrap();
    (home, s)
}

fn edit(s: &Store, ops: Vec<ZoneOp>) -> ZoneOut {
    s.act(Arrange {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
}

fn chain(s: &Store, n: u64, ring: bool) -> Vec<Id> {
    edit(s, vec![ZoneOp::Chain { count: n, ring }])
        .bins
        .into_iter()
        .collect()
}

fn check(s: &Store, bins: &[Id]) -> ComponentRef<Zone> {
    let pin = s.pin().unwrap();
    let zone = pin.component_of::<Zone>(bins[0]).unwrap().unwrap();
    assert_eq!(zone.label(), *bins.iter().min().unwrap());
    for &id in bins {
        assert_eq!(pin.component_of::<Zone>(id).unwrap(), Some(zone));
    }
    assert_eq!(
        pin.output::<ZoneCover>(&zone).unwrap(),
        Some(bins.len() as u64)
    );
    zone
}

#[test]
fn split_zone_labels_and_answers_survive_cold_reopen() {
    let disk = RamDisk::new();
    let (home, s) = world(&disk);
    let bins = chain(&s, 5, false);
    edit(
        &s,
        vec![ZoneOp::UnrelateLane {
            from: bins[1],
            to: bins[2],
        }],
    );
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
        Err(ref e) if e.code() == "HOST_UNDECLARED"));
    let whole = check(&s, &ids);
    let stats = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .settlement_stats::<ZoneCover>(None)
            .unwrap()
    };
    let before = stats();
    edit(
        &s,
        vec![ZoneOp::UnrelateLane {
            from: ids[5],
            to: ids[0],
        }],
    );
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
    edit(
        &s,
        vec![ZoneOp::UnrelateLane {
            from: ids[2],
            to: ids[3],
        }],
    );
    assert_eq!(
        stats().since(before).unwrap().settlement.component_splits,
        1
    );
    check(&s, &ids[..3]);
    let lost = check(&s, &ids[3..]);
    assert_eq!(old.component_of::<Zone>(ids[5]).unwrap(), Some(whole));
    edit(
        &s,
        vec![ZoneOp::RelateLane {
            from: ids[2],
            to: ids[3],
        }],
    );
    assert_eq!(stats().since(before).unwrap().settlement.component_joins, 1);
    assert_eq!(s.pin().unwrap().output::<ZoneCover>(&lost).unwrap(), None);
    check(&s, &ids);
    let before = stats();
    edit(
        &s,
        vec![
            ZoneOp::UnrelateLane {
                from: ids[2],
                to: ids[3],
            },
            ZoneOp::RelateLane {
                from: ids[5],
                to: ids[0],
            },
        ],
    );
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
        edit(
            &s,
            vec![ZoneOp::UnrelateLane {
                from: ids[2],
                to: ids[3],
            }],
        );
        check(&s, &ids);
        branches.switch(MAIN).unwrap();
        edit(
            &s,
            vec![ZoneOp::UnrelateLane {
                from: ids[5],
                to: ids[0],
            }],
        );
        check(&s, &ids);
        branches.merge_branch(fork, None, None).unwrap();
        check(&s, &ids[..3]);
        check(&s, &ids[3..]);
        ids
    };
    let (_home, s) = world(&disk);
    check(&s, &ids[3..]);
    edit(
        &s,
        vec![ZoneOp::RelateLane {
            from: ids[5],
            to: ids[0],
        }],
    );
    check(&s, &ids);
}

#[test]
fn grounded_and_world_mounts_never_bridge_mobile_covers() {
    let disk = RamDisk::new();
    let (bins, bridge) = {
        let (_home, s) = world(&disk);
        let seeded = edit(&s, vec![ZoneOp::SeedGroundedAndMounts]);
        (seeded.bins, seeded.mounts[0])
    };
    let (_home, s) = world(&disk);
    let island = |i: usize| s.pin().unwrap().component_of::<Island>(bins[i]).unwrap();
    let size = |i| {
        s.pin()
            .unwrap()
            .output::<Size>(&island(i).unwrap())
            .unwrap()
            .unwrap()
    };
    assert_eq!(island(0), None);
    assert_ne!(island(1), island(3));
    assert_eq!((size(1), size(4)), (2, 2));
    edit(
        &s,
        vec![ZoneOp::SetGrounded {
            bin: bins[0],
            grounded: false,
        }],
    );
    assert_eq!(size(4), 5);
    edit(
        &s,
        vec![ZoneOp::SetGrounded {
            bin: bins[0],
            grounded: true,
        }],
    );
    assert_eq!(size(4), 2);
    edit(
        &s,
        vec![ZoneOp::SetMountActive {
            mount: bridge,
            active: true,
        }],
    );
    assert_eq!(size(4), 4);
    edit(
        &s,
        vec![
            ZoneOp::SetMountB {
                mount: bridge,
                b: Some(bins[4]),
            },
            ZoneOp::DeleteBin { bin: bins[4] },
        ],
    );
    assert_eq!(island(4), None);
    assert_eq!((size(1), size(3)), (2, 1));
}

worth_program! {
    pub struct Yard;
    name:"stock.yard",

    declare: [Depot,Bin,Mount, Size, Arrange, TransferLane],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

mod connectivity;
