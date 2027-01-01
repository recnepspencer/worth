//! Ranked subjects settle one rank at a time. A successor may settle
//! before or after the rack that drops its parent.
use super::*;
use worth_query_host::PinnedSnapshot;
use worth_query_host::SnapshotRead;

#[derive(WorthEntity)]
#[worth(name = "storage.rack", disclosed_with = Warehouse)]
pub struct Rack {
    pub warehouse: EntityRef<Warehouse>,
    pub height: u64,
    pub parcels: BoundedString<64>,
}

#[derive(WorthProducer)]
#[worth(name = "storage.load", subject = Rack, output = u64, emits(Parcel), rank = Rack::HEIGHT, owner = Rack::WAREHOUSE, reads(Rack::{HEIGHT, PARCELS}))]
pub struct Load;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "storage.hoist_op")]
#[repr(u8)]
pub enum HoistOp {
    SeedRacks {
        plans: Vec<BoundedString<64>>,
    } = 1,
    SeedDonors = 2,
    SetRackParcels {
        rack: EntityRef<Rack>,
        parcels: BoundedString<64>,
    } = 3,
    DeleteRack {
        rack: EntityRef<Rack>,
    } = 4,
}

#[derive(worth_query_decl::WorthAction)]
#[worth(name = "storage.hoist", writes(Warehouse, Rack))]
pub struct Hoist {
    pub ops: worth_query_decl::BoundedVec<HoistOp, 4096>,
}

impl<P> worth_query_host::InstalledAction<P> for Hoist
where
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Warehouse>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Rack>,
{
    type Made = worth_query_decl::BoundedVec<EntityRef<Rack>, 65536>;
    type Refusal = Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let rows = (|| -> Result<Vec<EntityRef<Rack>>, Error> {
            let mut out = Vec::new();
            for op in input.ops.as_slice().iter().cloned() {
                match op {
                    HoistOp::SeedRacks { plans } => {
                        let warehouse = d.insert(Warehouse { revision: 0 })?;
                        for (height, parcels) in (0u64..).zip(plans) {
                            out.push(d.insert(Rack {
                                warehouse,
                                height,
                                parcels,
                            })?);
                        }
                    }
                    HoistOp::SeedDonors => {
                        let warehouse = d.insert(Warehouse { revision: 0 })?;
                        out.push(d.insert(Rack {
                            warehouse,
                            height: 2,
                            parcels: text("a=first"),
                        })?);
                        out.push(d.insert(Rack {
                            warehouse,
                            height: 90,
                            parcels: text("b=second"),
                        })?);
                    }
                    HoistOp::SetRackParcels { rack, parcels } => {
                        d.set(rack, Rack::PARCELS, parcels)?;
                    }
                    HoistOp::DeleteRack { rack } => d.delete(rack)?,
                }
            }
            Ok(out)
        })()?;
        Ok(worth_query_decl::BoundedVec::new(rows)?)
    }
}

worth_program! {
    pub struct Racks;
    name: "storage.racks",



    declare: [Warehouse, Rack, Parcel, Load, Hoist, ParcelNames, Parcels],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A warehouse with one rack on each rank.
fn racks(plans: [&str; 3]) -> (Home<Racks>, Session<Racks>, Vec<EntityRef<Rack>>) {
    let (home, _) =
        worth_query_open::HomeBuilder::<Racks>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Rack::HEIGHT, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_row_producer::<Load>(|r, id, rows| {
                let plan = r.read_field(id, Rack::PARCELS)?;
                Ok(stow(
                    rows,
                    r.read_field(id, Rack::HEIGHT)?,
                    plan.as_str(),
                    false,
                )?)
            })
            .open()
            .unwrap();
    let who = principal(&home, "keeper", OWNER);
    let s = home.session(who).unwrap();
    let racks = s
        .act(Hoist {
            ops: worth_query_decl::BoundedVec::new(vec![HoistOp::SeedRacks {
                plans: plans.into_iter().map(text).collect(),
            }])
            .unwrap(),
        })
        .unwrap();
    (home, s, racks.to_vec())
}

fn live(pin: &PinnedSnapshot<Racks>) -> Vec<EntityId> {
    let page = pin.query(Parcels).unwrap();
    page.rows().iter().map(|r| r.id().unwrap().id()).collect()
}

#[test]
fn a_parcel_dropped_and_restored_by_a_draft_lands_on_any_rank() {
    for (from, to) in [(0, 2), (2, 0), (1, 1)] {
        let mut plans = [""; 3];
        plans[from] = "here=thing";
        let (_home, s, racks) = racks(plans);
        let gesture = s.begin_gesture().unwrap();
        for (rack, plan) in [(from, ""), (to, "there=thing")] {
            gesture
                .act(Hoist {
                    ops: worth_query_decl::BoundedVec::new(vec![HoistOp::SetRackParcels {
                        rack: racks[rack],
                        parcels: text(plan),
                    }])
                    .unwrap(),
                })
                .unwrap();
        }
        let held = live(&s.pin().unwrap());
        gesture.adopt(None).unwrap();
        let pin = s.pin().unwrap();
        assert_eq!(live(&pin), held);
        let page = pin.query(Parcels).unwrap();
        let row = pin.row(page.rows()[0].id().unwrap()).unwrap();
        assert_eq!((row.shelf, row.key.as_str()), (to as u64, "there"));
    }
}

#[test]
fn a_lineage_crosses_ranks_in_both_directions() {
    let (_home, s, racks) = racks(["", "w=first", ""]);
    let _who = s.principal();
    let live = || live(&s.pin().unwrap());
    let whole = s.pin().unwrap().name_of(live()[0]).unwrap().unwrap();
    let plan = |plans: [&str; 3]| {
        let ops = racks
            .iter()
            .zip(plans)
            .map(|(&rack, plan)| HoistOp::SetRackParcels {
                rack,
                parcels: text(plan),
            })
            .collect();
        s.act(Hoist {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        })
        .unwrap();
    };
    let resolve = |selection| s.pin().unwrap().resolve_name(whole, selection).unwrap();

    // One successor below the parent's rank and one above it.
    plan(["a<w#1", "", "b<w#2"]);
    let mut both = live();
    both.sort();
    let ResolvedName::Plural(mut found) = resolve(NameSelection::AllDescendants) else {
        panic!("the split leads to both successors");
    };
    found.sort();
    assert_eq!(found, both);
    plan(["", "m<a+b", ""]);
    assert_eq!(live().len(), 1);
    assert_eq!(
        resolve(NameSelection::Exact),
        ResolvedName::Exact(live()[0])
    );
}

#[derive(WorthProducer)]
#[worth(names(ParcelNames), name="storage.resolve", subject = Rack, output=u64, reads(Rack::{HEIGHT, PARCELS}, Parcel::SHELF))]
pub struct LocateDonor;
worth_program! {
    pub struct Donors;
    name: "storage.donors",



    declare: [Warehouse, Rack, Parcel, LocateDonor,Load, Hoist, ParcelNames, Parcels],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_late_name_donor_holds_its_readers() {
    use std::sync::{Arc, Mutex, OnceLock};
    for remove in [false, true] {
        let donor = Arc::new(OnceLock::<EntityName>::new());
        let armed = donor.clone();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let observed = calls.clone();
        let home =
            worth_query_open::HomeBuilder::<Donors>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_producer::<LocateDonor>(move |r, id| {
                    if r.read_field(id, Rack::HEIGHT)? == 2 {
                        r.read_field(id, Rack::PARCELS)?;
                        if let Some(&name) = armed.get() {
                            observed.lock().unwrap().push(r.resolve_name::<ParcelNames>(
                                name,
                                NameSelection::AllDescendants,
                            )?);
                        }
                    }
                    Ok(0)
                })
                .bind_footprint(Rack::HEIGHT, 1, |_| {
                    worth_query_decl::lowering::Footprint::Keys(vec![1])
                })
                .bind_row_producer::<Load>(|r, id, rows| {
                    let plan = r.read_field(id, Rack::PARCELS)?;
                    Ok(stow(
                        rows,
                        r.read_field(id, Rack::HEIGHT)?,
                        plan.as_str(),
                        false,
                    )?)
                })
                .open()
                .unwrap()
                .0;
        let who = principal(&home, "keeper", OWNER);
        let s = home.session(who).unwrap();
        let seeded = s
            .act(Hoist {
                ops: worth_query_decl::BoundedVec::new(vec![HoistOp::SeedDonors]).unwrap(),
            })
            .unwrap();
        let (early, late) = (seeded[0], seeded[1]);
        let pin = s.pin().unwrap();
        let holder = |height| {
            pin.query(Parcels)
                .unwrap()
                .rows()
                .iter()
                .map(|r| r.id().unwrap())
                .find(|&id| pin.row(id).unwrap().shelf == height)
                .unwrap()
                .id()
        };
        let keep = holder(2);
        donor
            .set(pin.name_of(holder(90)).unwrap().unwrap())
            .unwrap();
        let second_op = if remove {
            HoistOp::DeleteRack { rack: late }
        } else {
            HoistOp::SetRackParcels {
                rack: late,
                parcels: text(""),
            }
        };
        s.act(Hoist {
            ops: worth_query_decl::BoundedVec::new(vec![
                HoistOp::SetRackParcels {
                    rack: early,
                    parcels: text("a<<a+b"),
                },
                second_op,
            ])
            .unwrap(),
        })
        .unwrap();
        assert_eq!(*calls.lock().unwrap(), [ResolvedName::Exact(keep)]);
    }
}
