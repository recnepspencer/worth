//! Ranked subjects settle one rank at a time. A successor may settle
//! before or after the rack that drops its parent.
use super::*;

#[derive(WorthSchema)]
#[worth(entity = "storage.rack", disclosed_with = Warehouse)]
pub struct Rack {
    pub warehouse: EntityRef<Warehouse>,
    pub height: u64,
    pub parcels: BoundedString<64>,
}

#[derive(WorthProducer)]
#[worth(producer = "storage.load", evaluation = fresh, output = u64, reads(Rack), required,
        emits(Parcel), rank = Rack::HEIGHT, owner = Rack::WAREHOUSE, stage = 0)]
pub struct Load;

#[derive(WorthAction)]
#[worth(action = "storage.hoist", writes(Warehouse, Rack))]
pub struct Hoist {}

worth_program! {
    pub struct Racks;
    name: "storage.racks",
    entities: [Warehouse, Rack, Parcel],
    actions: [Hoist],
    producers: [Load],
    queries: [Parcels],
    naming: [ParcelNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_lineage_crosses_ranks_in_both_directions() {
    let (home, _) = Home::<Racks>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Load, Rack>(|r, id, rows| {
            let plan = r.field(id, Rack::PARCELS)?;
            stow(rows, r.field(id, Rack::HEIGHT)?, plan.as_str(), false)
        })
        .open()
        .unwrap();
    let who = principal(&home, "keeper", OWNER);
    let s = home.session(who).unwrap();
    let (racks, _) = s
        .act::<Hoist, _>(Run::Fresh, who, None, |d| {
            let warehouse = d.insert(Warehouse { revision: 0 })?;
            let mut racks = Vec::new();
            for (height, plan) in [(0, ""), (1, "w=first"), (2, "")] {
                racks.push(d.insert(Rack {
                    warehouse,
                    height,
                    parcels: text(plan),
                })?);
            }
            Ok(racks)
        })
        .and_then(Acted::executed)
        .unwrap();
    let live = || -> Vec<_> {
        let pin = s.pin().unwrap();
        let page = pin.query(Parcels).unwrap();
        page.rows().iter().map(|r| r.id().unwrap().id()).collect()
    };
    let whole = s.pin().unwrap().name_of(live()[0]).unwrap().unwrap();
    let plan = |plans: [&str; 3]| {
        s.act::<Hoist, _>(Run::Fresh, who, None, |d| {
            for (&rack, plan) in racks.iter().zip(plans) {
                d.set(rack, Rack::PARCELS, text(plan))?;
            }
            Ok(())
        })
        .and_then(Acted::executed)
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
