//! A parcel leaves one bay and returns to another. Whatever wave or rank each
//! bay settles in, the landed parcel is the one the draft had, with its name
//! and with every authored link the draft or main gave it.
use super::*;
use worth_query_decl::lowering::{Action, Declares, Entity, Query, Relation};
use worth_query_host::{Draft, PinnedSnapshot, SnapshotRead};
use worth_query_ops::{OpsDraftAdvancedExt, OpsReadExt};

mod every_case;

#[derive(WorthEntity)]
#[worth(name = "storage.bay", disclosed_with = Warehouse)]
pub struct Bay {
    pub warehouse: EntityRef<Warehouse>,
    pub height: u64,
    pub parcels: BoundedString<64>,
    pub crates: BoundedString<16>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.stands", from = Bay, to = Crate)]
pub struct Stands;

/// Unlike a tag, it forbids its parcel to leave.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.pins_parcel", from = Warehouse, to = Parcel)]
pub struct PinsParcel;

/// Forbids the parcel below to leave from under this one.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.rests_on", from = Parcel, to = Parcel)]
pub struct RestsOn;

/// A bond is a row of its own, which no producer may erase.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.bonded", from = Parcel, to = Parcel, identifiable)]
pub struct Bonded {
    pub strength: u64,
}

/// A bond whose parcels may leave it.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.paired", from = Parcel, to = Parcel, on_delete = detach, identifiable)]
pub struct Paired {
    pub strength: u64,
}

/// A bay holds its crate a wave after it asks for one.
#[derive(WorthProducer)]
#[worth(name = "storage.lift", subject = Bay, output = u64, emits(Crate, Stands), reads(Bay::CRATES))]
pub struct Lift;

#[derive(WorthProducer)]
#[worth(name = "storage.shelve", subject = Bay, output = u64, emits(Parcel), reads(Bay::{HEIGHT, PARCELS}, Crate::KEY), outgoing(Stands))]
pub struct Shelve;

/// [`Shelve`], one height after another.
#[derive(WorthProducer)]
#[worth(name = "storage.climb", subject = Bay, output = u64, emits(Parcel), rank = Bay::HEIGHT, owner = Bay::WAREHOUSE, reads(Bay::{HEIGHT, PARCELS}))]
pub struct Climb;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "storage.stock_op")]
#[repr(u8)]
pub enum StockOp {
    SeedTwoBays {
        plan0: BoundedString<64>,
        plan1: BoundedString<64>,
    } = 1,
    SetBayParcels {
        bay: EntityRef<Bay>,
        parcels: BoundedString<64>,
    } = 2,
    SetBayCrated {
        bay: EntityRef<Bay>,
        parcels: BoundedString<64>,
    } = 3,
    DeleteBay {
        bay: EntityRef<Bay>,
    } = 4,
    Tag {
        warehouse: EntityRef<Warehouse>,
        parcel: EntityRef<Parcel>,
    } = 5,
    Pin {
        warehouse: EntityRef<Warehouse>,
        parcel: EntityRef<Parcel>,
    } = 6,
    Rest {
        top: EntityRef<Parcel>,
        below: EntityRef<Parcel>,
    } = 7,
    Bond {
        from: EntityRef<Parcel>,
        to: EntityRef<Parcel>,
    } = 8,
    Pair {
        from: EntityRef<Parcel>,
        to: EntityRef<Parcel>,
    } = 9,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.stock_out",version=1,life=owner)]
pub struct StockOut {
    pub warehouse: Option<EntityRef<Warehouse>>,
    pub bays: worth_query_decl::BoundedVec<EntityRef<Bay>, 4096>,
}

#[derive(worth_query_decl::WorthAction)]
#[worth(
    name = "storage.stock",
    writes(Warehouse, Bay, TagsParcel, PinsParcel, RestsOn, Bonded, Paired)
)]
pub struct Stock {
    pub ops: worth_query_decl::BoundedVec<StockOp, 4096>,
}

impl<P: worth_query_decl::lowering::ProgramScope> worth_query_host::InstalledAction<P> for Stock
where
    P: worth_query_decl::lowering::ProgramScope
        + Declares<Entity, Warehouse>
        + Declares<Entity, Bay>
        + Declares<Entity, Parcel>
        + Declares<Relation, TagsParcel>
        + Declares<Relation, PinsParcel>
        + Declares<Relation, RestsOn>
        + Declares<Relation, Bonded>
        + Declares<Relation, Paired>,
{
    type Made = StockOut;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = StockOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                StockOp::SeedTwoBays { plan0, plan1 } => {
                    let warehouse = d.insert(Warehouse { revision: 0 })?;
                    let b0 = d.insert(Bay {
                        warehouse,
                        height: 0,
                        parcels: plan0,
                        crates: text(""),
                    })?;
                    let b1 = d.insert(Bay {
                        warehouse,
                        height: 1,
                        parcels: plan1,
                        crates: text(""),
                    })?;
                    out.warehouse = Some(warehouse);
                    out.bays.try_extend([b0, b1])?;
                }
                StockOp::SetBayParcels { bay, parcels } => d.set(bay, Bay::PARCELS, parcels)?,
                StockOp::SetBayCrated { bay, parcels } => {
                    d.set(bay, Bay::PARCELS, parcels)?;
                    d.set(bay, Bay::CRATES, text("c"))?;
                }
                StockOp::DeleteBay { bay } => d.delete(bay)?,
                StockOp::Tag { warehouse, parcel } => d.relate::<TagsParcel>(warehouse, parcel)?,
                StockOp::Pin { warehouse, parcel } => d.relate::<PinsParcel>(warehouse, parcel)?,
                StockOp::Rest { top, below } => d.relate::<RestsOn>(top, below)?,
                StockOp::Bond { from, to } => {
                    d.relate_identified(from, to, Bonded { strength: 1 })?;
                }
                StockOp::Pair { from, to } => {
                    d.relate_identified(from, to, Paired { strength: 1 })?;
                }
            }
        }
        Ok(out)
    }
}

worth_program! {
    pub struct Waves;
    name: "storage.waves",




    declare: [Warehouse, Bay, Parcel, Crate, Lift, Shelve, Stock, ParcelNames, Parcels, Stands, TagsParcel, PinsParcel, RestsOn, Bonded, Paired],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Heights;
    name: "storage.heights",




    declare: [Warehouse, Bay, Parcel, Climb, Stock, ParcelNames, Parcels, TagsParcel, PinsParcel, RestsOn, Bonded, Paired],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

trait Depot:
    worth_query_decl::WorthProgram
    + Sized
    + Declares<Entity, Warehouse>
    + Declares<Entity, Bay>
    + Declares<Entity, Parcel>
    + Declares<Relation, TagsParcel>
    + Declares<Relation, PinsParcel>
    + Declares<Relation, RestsOn>
    + Declares<Relation, Bonded>
    + Declares<Relation, Paired>
    + Declares<Action, Stock>
    + Declares<Query, Parcels>
{
    fn open() -> Home<Self>;
}

impl Depot for Waves {
    fn open() -> Home<Self> {
        worth_query_open::HomeBuilder::<Self>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Lift>(|r, id, rows| {
                let key = r.read_field(id, Bay::CRATES)?;
                if !key.as_str().is_empty() {
                    let slot = rows.put(PlanKey::word("crate"), NewCrate { key })?;
                    rows.link::<Stands>(id.into(), slot.into())?;
                }
                Ok(0)
            })
            .bind_row_producer::<Shelve>(|r, id, rows| {
                let crated = !r.outgoing::<Stands>(id)?.is_empty();
                let plan = r.read_field(id, Bay::PARCELS)?;
                Ok(stow(
                    rows,
                    r.read_field(id, Bay::HEIGHT)?,
                    plan.as_str(),
                    crated,
                )?)
            })
            .open()
            .unwrap()
            .0
    }
}

impl Depot for Heights {
    fn open() -> Home<Self> {
        worth_query_open::HomeBuilder::<Self>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Bay::HEIGHT, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_row_producer::<Climb>(|r, id, rows| {
                let plan = r.read_field(id, Bay::PARCELS)?;
                Ok(stow(
                    rows,
                    r.read_field(id, Bay::HEIGHT)?,
                    plan.as_str(),
                    false,
                )?)
            })
            .open()
            .unwrap()
            .0
    }
}

/// A warehouse with a bay on each of two heights.
struct Site<P: worth_query_decl::lowering::ProgramScope> {
    _home: Home<P>,
    s: Session<P>,
    warehouse: EntityRef<Warehouse>,
    bays: [EntityRef<Bay>; 2],
}

/// What one commit does.
#[derive(Clone, Copy, Debug)]
enum Step {
    Plan(usize, &'static str),
    /// A plan, and the crate that decides a wave later which of it counts.
    Crated(usize, &'static str),
    Delete(usize),
    Tag(EntityRef<Parcel>),
    Pin(EntityRef<Parcel>),
    Rest([EntityRef<Parcel>; 2]),
    Bond([EntityRef<Parcel>; 2]),
    Pair([EntityRef<Parcel>; 2]),
}

impl<P: Depot> Site<P> {
    fn new(plans: [&str; 2]) -> Self {
        let home = P::open();
        let who = principal(&home, "keeper", OWNER);
        let s = home.session(who).unwrap();
        let seeded = s
            .act(Stock {
                ops: worth_query_decl::BoundedVec::new(vec![StockOp::SeedTwoBays {
                    plan0: text(plans[0]),
                    plan1: text(plans[1]),
                }])
                .unwrap(),
            })
            .unwrap();
        Self {
            _home: home,
            s,
            warehouse: seeded.warehouse.unwrap(),
            bays: [seeded.bays[0], seeded.bays[1]],
        }
    }

    fn op_of(&self, step: Step) -> StockOp {
        match step {
            Step::Plan(bay, plan) => StockOp::SetBayParcels {
                bay: self.bays[bay],
                parcels: text(plan),
            },
            Step::Crated(bay, plan) => StockOp::SetBayCrated {
                bay: self.bays[bay],
                parcels: text(plan),
            },
            Step::Delete(bay) => StockOp::DeleteBay {
                bay: self.bays[bay],
            },
            Step::Tag(parcel) => StockOp::Tag {
                warehouse: self.warehouse,
                parcel,
            },
            Step::Pin(parcel) => StockOp::Pin {
                warehouse: self.warehouse,
                parcel,
            },
            Step::Rest([top, below]) => StockOp::Rest { top, below },
            Step::Bond([from, to]) => StockOp::Bond { from, to },
            Step::Pair([from, to]) => StockOp::Pair { from, to },
        }
    }

    /// Takes every step in one commit.
    fn commit(&self, steps: &[Step]) -> Result<(), Error> {
        let ops = steps.iter().map(|&step| self.op_of(step)).collect();
        self.s
            .act(Stock {
                ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
            })
            .map_err(worth_query_host::Error::from)
            .map(drop)
    }

    fn take(&self, step: Step) {
        self.commit(&[step])
            .unwrap_or_else(|e| panic!("{step:?}: {e:?}"));
    }

    /// Every live parcel with its bay, key and name, and whether the
    /// warehouse tags it.
    fn held(&self) -> Vec<(EntityId, u64, String, Option<EntityName>, bool)> {
        let pin: PinnedSnapshot<P> = self.s.pin().unwrap();
        let page = pin.query(Parcels).unwrap();
        let ids = page.rows().iter().map(|r| r.id().unwrap());
        ids.map(|id| {
            let row = pin.row(id).unwrap();
            let name = pin.name_of(id.id()).unwrap();
            let tag = pin.edge::<TagsParcel>(self.warehouse, id).unwrap();
            (id.id(), row.shelf, row.key.to_string(), name, tag)
        })
        .collect()
    }

    fn only(&self) -> EntityRef<Parcel> {
        let [(id, ..)] = self.held()[..] else {
            panic!("one parcel");
        };
        EntityRef::new(id).unwrap()
    }

    /// Lands `steps` as a draft, while main takes `main`. A gesture is
    /// adopted and a branch is previewed and merged.
    fn land(&self, steps: &[Step], main: &[Step], gesture: bool) -> Result<(), Error> {
        if gesture {
            let gesture = self.s.begin_gesture().unwrap();
            for &step in steps {
                gesture
                    .act(Stock {
                        ops: worth_query_decl::BoundedVec::new(vec![self.op_of(step)]).unwrap(),
                    })
                    .unwrap_or_else(|e| panic!("{step:?}: {e:?}"));
            }
            main.iter().for_each(|&step| self.take(step));
            return gesture.adopt(None).map(drop);
        }
        let draft = self.s.branches().create("draft").unwrap();
        self.s.branches().switch(draft).unwrap();
        steps.iter().for_each(|&step| self.take(step));
        self.s.branches().switch(MAIN).unwrap();
        main.iter().for_each(|&step| self.take(step));
        let preview = self
            .s
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(draft))?;
        let landed = self.s.branches();
        let landed = landed.merge_branch(draft, None, None).map(drop);
        assert_eq!(preview.conflicts().is_empty(), landed.is_ok(), "{landed:?}");
        landed
    }
}

/// One plain commit, whose first wave does not see the crate yet.
#[test]
fn a_parcel_absent_from_one_wave_of_a_commit_keeps_its_links() {
    let site = Site::<Waves>::new(["w=first", ""]);
    let parcel = site.only();
    site.take(Step::Tag(parcel));
    site.take(Step::Pin(parcel));
    let before = site.held();
    site.take(Step::Crated(0, "~other=o ^w=first"));
    assert_eq!(site.held(), before);
}

#[test]
fn a_pinned_parcel_refuses_to_leave_in_any_landing() {
    for gesture in [true, false] {
        for step in [Step::Plan(0, ""), Step::Delete(0)] {
            let site = Site::<Waves>::new(["w=first", ""]);
            let parcel = site.only();
            let held = site.held();
            let landed = site.land(&[step], &[Step::Pin(parcel)], gesture);
            let refused = format!("{:?}", landed.unwrap_err());
            assert!(refused.contains("BlockedDelete"), "{refused}");
            assert_eq!(site.held(), held);
        }
    }
}

/// Each forbids the other to leave first, so no order of the two will do.
#[test]
fn parcels_resting_on_each_other_leave_only_together() {
    let both = [Step::Plan(0, ""), Step::Plan(1, "")];
    let site = Site::<Waves>::new(["a=first", "b=second"]);
    let held = site.held();
    let [a, b] = [0, 1].map(|at: usize| EntityRef::new(held[at].0).unwrap());
    site.take(Step::Rest([a, b]));
    site.take(Step::Rest([b, a]));
    for step in both {
        let refused = format!("{:?}", site.commit(&[step]).unwrap_err());
        assert!(refused.contains("BlockedDelete"), "{refused}");
    }
    assert_eq!(site.held(), held);
    site.commit(&both).unwrap();
    assert_eq!(site.held(), []);
}

/// Leaving together takes a plain link along, but never a row someone wrote.
#[test]
fn bonded_parcels_cannot_leave_even_together() {
    for bond in [Step::Bond, Step::Pair] {
        for flip in [false, true] {
            let site = Site::<Waves>::new(["a=first", "b=second"]);
            let held = site.held();
            let mut ends = [0, 1].map(|at: usize| EntityRef::new(held[at].0).unwrap());
            if flip {
                ends.reverse();
            }
            site.take(bond(ends));
            let both = [Step::Plan(0, ""), Step::Plan(1, "")];
            let refused = format!("{:?}", site.commit(&both).expect_err("a bond is left"));
            assert!(
                refused.contains("BlockedDelete")
                    || refused.contains("retraction would erase an identified relation"),
                "{refused}"
            );
            assert_eq!(site.held(), held);
            let pin = site.s.pin().unwrap();
            let [from, to] = ends;
            let bonded = pin.edge::<Bonded>(from, to).unwrap();
            let paired = pin.edge::<Paired>(from, to).unwrap();
            assert!(bonded != paired);
        }
    }
}
