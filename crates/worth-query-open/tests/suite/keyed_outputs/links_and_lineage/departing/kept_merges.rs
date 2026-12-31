//! A queued birth already occupies its slot when a kept merge is checked.
use super::*;

const SEPARATE: u64 = 1;
const JOINED: u64 = 2;
const REOPEN: u64 = 3;
const RELEASE: u64 = 4;

fn setup_merge() -> World {
    let home =
        worth_query_open::HomeBuilder::<Shipping>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Pack>(|r, id, rows| {
                let mode = r.read_field(id, Order::MODE)?;
                let price = r.read_field(id, Order::PRICE)?;
                let right = rows.put(PlanKey::word("right"), NewPackage { part: mode, price })?;
                if mode == SEPARATE {
                    rows.name(right, NamePlan::birth::<Names>(&PlanKey::word("right")))?;
                } else {
                    // A gesture can explicitly release the plan before reopening
                    // the slot. Adoption sees only the parent's settled keeper.
                    let released = r.departing::<Package>()?.iter().any(|p| {
                        *p.key() == PlanKey::word("right")
                            && matches!(p.field(Package::PART), Ok(RELEASE))
                    });
                    if mode != RELEASE && !released {
                        rows.name(
                            right,
                            NamePlan::merge_keeping(
                                PlanKey::word("right"),
                                &[PlanKey::word("whole")],
                            ),
                        )?;
                    }
                }
                // The independent price edit lets a merge combine a source
                // keeper with a root absent on both final heads.
                let whole = match mode {
                    SEPARATE => price < 55,
                    JOINED => price >= 55,
                    _ => mode == REOPEN,
                };
                if whole {
                    let slot = rows.put(PlanKey::word("whole"), NewPackage { part: 0, price })?;
                    rows.name(
                        slot,
                        NamePlan::renewable_birth::<Names>(&PlanKey::word("shipment")),
                    )?;
                }
                Ok(mode)
            })
            .bind_producer::<Contents>(|r, id| {
                Ok(r.read_field(id, Package::PART)?.to_be_bytes().to_vec())
            })
            .bind_producer::<Total>(|r, id| Ok(r.read_field(id, Order::MODE)?))
            .open()
            .unwrap()
            .0;
    start_with(home, SEPARATE)
}

fn settled() -> World {
    let w = setup_merge();
    let held = current(&w.s);
    assert_eq!(held.len(), 2);
    w.mode(JOINED).unwrap();
    assert_eq!(current(&w.s), held[1..]);
    w
}

fn refuses(w: &World, change: impl FnOnce() -> Result<(), Error>) {
    let before = w.s.pin().unwrap().commit();
    let held = current(&w.s);
    let result = change();
    assert!(
        matches!(
            result.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Relational(e))
            if matches!(**e, worth_relational::Error::Naming("a merged row is still in the set"))
        ),
        "{result:?}"
    );
    assert_eq!(w.s.pin().unwrap().commit(), before);
    assert_eq!(current(&w.s), held);
    let price = w.s.pin().unwrap().row(w.order).unwrap().price + 1;
    w.price(price);
    assert_eq!(current(&w.s), held);
    assert_eq!(w.s.pin().unwrap().row(held[0].entity).unwrap().price, price);
}

#[test]
fn a_repeated_kept_merge_refuses_a_renewal_in_its_absorbed_slot() {
    let w = settled();
    refuses(&w, || w.mode(REOPEN));
}

#[test]
fn adoption_checks_the_absorbed_slot_against_the_parent_plan() {
    let w = settled();
    let gesture = w.s.begin_gesture().unwrap();
    for mode in [RELEASE, REOPEN] {
        gesture
            .act(
                Run::fresh(gesture.pin().unwrap().principal(), Ship {}),
                |d, _| d.set(w.order, Order::MODE, mode),
            )
            .and_then(Acted::executed)
            .unwrap();
    }
    assert_eq!(histories(&gesture.pin().unwrap()).unwrap().len(), 2);
    refuses(&w, || gesture.adopt(None).map(drop));
}

#[test]
fn an_imported_keeper_cannot_absorb_a_slot_in_the_merged_set() {
    let w = setup_merge();
    let source = w.fork();
    w.mode(JOINED).unwrap();
    let b = w.s.branches();
    b.switch(MAIN).unwrap();
    w.price(55);
    refuses(&w, || {
        b.review(worth_query_host::ReviewTarget::Merge(source))
            .map(drop)
    });
    refuses(&w, || b.merge_branch(source, None, None).map(drop));
}
