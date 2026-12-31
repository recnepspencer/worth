//! A shelf's producer also links the shelf itself to its warehouse. Those
//! links belong to the shelf and leave with it, whichever way its deletion
//! reaches a branch.
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.rests_in", from = Shelf, to = Warehouse)]
pub struct RestsIn;

#[derive(WorthProducer)]
#[worth(name = "storage.settle", subject = Shelf, output = u64, emits(Parcel, RestsIn), reads(Shelf::{PARCELS, WAREHOUSE}, Warehouse::REVISION))]
pub struct Settle;

worth_program! {
    pub struct Anchors;
    name: "storage.anchors",
    entities: [Warehouse, Shelf, Parcel],
    relations: [RestsIn],
    actions: [Arrange],
    producers: [Settle],
    queries: [Parcels],
    naming: [ParcelNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_deleted_shelf_lands_without_the_links_its_producer_gave_it() {
    for (plan, gesture) in [
        ("", true),
        ("", false),
        ("w=first", true),
        ("w=first", false),
    ] {
        let (home, _) =
            worth_query_open::HomeBuilder::<Anchors>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_row_producer::<Settle>(|r, id, rows| {
                    let warehouse = r.read_field(id, Shelf::WAREHOUSE)?;
                    rows.link::<RestsIn>(id.into(), warehouse.into())?;
                    Ok(stow(
                        rows,
                        0,
                        r.read_field(id, Shelf::PARCELS)?.as_str(),
                        false,
                    )?)
                })
                .open()
                .unwrap();
        let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
        let (warehouse, shelf) = s
            .act(Run::fresh(s.principal(), Arrange {}), |d, _| {
                let warehouse = d.insert(Warehouse { revision: 0 })?;
                let shelf = d.insert(Shelf {
                    warehouse,
                    number: 0,
                    parcels: text(plan),
                    crates: text(""),
                })?;
                Ok((warehouse, shelf))
            })
            .and_then(Acted::executed)
            .unwrap()
            .0;
        let rests = |s: &Session<Anchors>| {
            let pin = s.pin().unwrap();
            pin.edge::<RestsIn>(shelf, warehouse).unwrap()
        };
        assert!(rests(&s));
        if gesture {
            let gesture = s.begin_gesture().unwrap();
            gesture
                .act(Run::fresh(s.principal(), Arrange {}), |d, _| {
                    d.delete(shelf)
                })
                .and_then(Acted::executed)
                .unwrap();
            gesture.adopt(None).unwrap();
        } else {
            let draft = s.branches().create("draft").unwrap();
            s.branches().switch(draft).unwrap();
            s.act(Run::fresh(s.principal(), Arrange {}), |d, _| {
                d.delete(shelf)
            })
            .and_then(Acted::executed)
            .unwrap();
            s.branches().switch(MAIN).unwrap();
            s.act(Run::fresh(s.principal(), Arrange {}), |d, _| {
                d.set(warehouse, Warehouse::REVISION, 1)
            })
            .and_then(Acted::executed)
            .unwrap();
            let preview = s
                .branches()
                .review(worth_query_host::ReviewTarget::Merge(draft))
                .unwrap();
            assert!(!preview.fast_forward() && preview.conflicts().is_empty());
            s.branches().merge_branch(draft, None, None).unwrap();
        }
        assert!(!rests(&s));
        let pin = s.pin().unwrap();
        assert!(!pin.exists(shelf).unwrap());
        assert!(pin.query(Parcels).unwrap().rows().is_empty());
    }
}
