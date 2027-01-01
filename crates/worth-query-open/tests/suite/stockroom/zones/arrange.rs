//! Stockroom edits shared by Storage and Yard.
use super::{Bin, Depot, EntityRef, Error, Id, Mount, TextKey, TransferLane};
use worth_query_decl::{WorthAction, WorthBinaryValue};
use worth_query_host::{Draft, InstalledAction};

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
    ReceivingBin {
        depot: EntityRef<Depot>,
    } = 13,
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
                ZoneOp::ReceivingBin { depot } => out.bins.try_push(d.insert_child(
                    depot,
                    &TextKey::new("receiving"),
                    Bin {
                        depot,
                        grounded: false,
                        number: 1,
                    },
                )?)?,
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
