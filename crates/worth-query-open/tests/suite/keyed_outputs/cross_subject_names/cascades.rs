//! Boxes are emitted too, and each emits its own parcels. A box that leaves
//! its shelf takes them along, though no producer runs for it again.
use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthEntity)]
#[worth(name = "storage.box", disclosed_with=Warehouse, via=warehouse, local_key=PlanKey)]
pub struct Box {
    pub plan: BoundedString<16>,

    pub warehouse: worth_query_decl::EntityRef<Warehouse>,
}

#[derive(WorthEntity)]
#[worth(name = "storage.seal", disclosed_with=Warehouse, via=warehouse, local_key=PlanKey)]
pub struct Seal {
    pub number: u64,

    pub warehouse: worth_query_decl::EntityRef<Warehouse>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.sealed_by", from = Crate, to = Seal)]
pub struct SealedBy;

/// Puts each entry of a shelf's plan into a box of its own.
#[derive(WorthProducer)]
#[worth(name = "storage.stack", subject = Shelf, output = u64, emits(Box), reads(Shelf::PARCELS, Crate::KEY, Seal::NUMBER), outgoing(Holds, SealedBy))]
pub struct Stack;

#[derive(WorthProducer)]
#[worth(name = "storage.unpack", subject = Box, output = u64, emits(Parcel), reads(Box::PLAN))]
pub struct Unpack;

/// Seals a crate, one wave after the crate lands.
#[derive(WorthProducer)]
#[worth(name = "storage.press", subject = Crate, output = u64, emits(Seal, SealedBy))]
pub struct Press;

worth_program! {
    pub struct Boxes;
    name: "storage.boxes",




    declare: [Warehouse, Shelf, Parcel, Crate, Box, Seal, Stack, Unpack, Pack, Press, Arrange, ParcelNames, Parcels, Holds, SealedBy],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The only shelf of a new warehouse.
fn shelf(home: &Home<Boxes>, plan: &str) -> (Session<Boxes>, EntityRef<Shelf>) {
    let who = principal(home, "keeper", OWNER);
    let s = home.session(who).unwrap();
    let warehouse = s
        .act(Run::fresh(Arrange::one(ArrangeOp::InsertWarehouse {
            revision: 0,
        })))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .warehouses[0];
    let shelf = s
        .act(Run::fresh(Arrange::one(ArrangeOp::InsertShelf {
            warehouse,
            number: 0,
            parcels: text(plan),
            crates: text(""),
        })))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .shelves[0];
    (s, shelf)
}

fn open_boxes() -> Home<Boxes> {
    worth_query_open::HomeBuilder::<Boxes>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_row_producer::<Stack>(|r, id, rows| {
            let mut sealed = false;
            for held in r.outgoing::<Holds>(id)? {
                sealed |= r.outgoing::<SealedBy>(held)?.into_iter().next().is_some();
            }
            for (key, origin) in entries(r.read_field(id, Shelf::PARCELS)?.as_str(), sealed) {
                let plan = text(&format!("{key}{origin}"));
                rows.put(PlanKey::word(&format!("{key}{origin}")), NewBox { plan })?;
            }
            Ok(0)
        })
        .bind_row_producer::<Unpack>(|r, id, rows| {
            Ok(stow(rows, 0, r.read_field(id, Box::PLAN)?.as_str(), false)?)
        })
        .bind_row_producer::<Pack>(|r, id, rows| {
            let key = r.read_field(id, Shelf::CRATES)?;
            if !key.as_str().is_empty() {
                let key = text(key.as_str());
                let slot = rows.put(PlanKey::word("crate"), NewCrate { key })?;
                rows.link::<Holds>(id.into(), slot.into())?;
            }
            Ok(0)
        })
        .bind_row_producer::<Press>(|_, id, rows| {
            let slot = rows.put(PlanKey::word("seal"), NewSeal { number: 0 })?;
            rows.link::<SealedBy>(id.into(), slot.into())?;
            Ok(0)
        })
        .open()
        .unwrap()
        .0
}

/// The live parcels by key, with the names they hold.
fn held(s: &Session<Boxes>) -> Vec<(String, EntityName)> {
    let pin = s.pin().unwrap();
    let page = pin.query(Parcels).unwrap();
    let ids = page.rows().iter().map(|r| r.id().unwrap());
    let mut held: Vec<_> = ids
        .map(|id| {
            let key = pin.row(id).unwrap().key.to_string();
            (key, pin.name_of(id.id()).unwrap().unwrap())
        })
        .collect();
    held.sort_by(|a, b| a.0.cmp(&b.0));
    held
}

fn arrange(s: &Session<Boxes>, shelf: EntityRef<Shelf>, plan: &str, crates: &str) {
    s.act(Run::fresh(Arrange {
        ops: worth_query_decl::BoundedVec::new(vec![
            ArrangeOp::SetShelfParcels {
                shelf,
                parcels: text(plan),
            },
            ArrangeOp::SetShelfCrates {
                shelf,
                crates: text(crates),
            },
        ])
        .unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
}

#[test]
fn parcels_of_a_vanished_box_continue_in_the_boxes_that_replace_it() {
    let home = open_boxes();
    let (s, shelf) = shelf(&home, "w=first keep=other");
    let [(_, keep), (_, whole)] = held(&s).try_into().unwrap();
    arrange(&s, shelf, "a<w#1 b<w#2 keep=other", "");
    let [(a, _), (b, _), (_, kept)] = held(&s).try_into().unwrap();
    assert_eq!((a.as_str(), b.as_str(), kept), ("a", "b", keep));
    let parts = |s: &Session<Boxes>| {
        let pin = s.pin().unwrap();
        match pin.resolve_name(whole, NameSelection::AllDescendants) {
            Ok(ResolvedName::Plural(ids)) => ids.len(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(parts(&s), 2);
    arrange(&s, shelf, "m<a+b keep=other", "");
    let [(_, kept), (_, merged)] = held(&s).try_into().unwrap();
    assert_eq!(kept, keep);
    let pin = s.pin().unwrap();
    let find = |name| pin.resolve_name(name, NameSelection::Exact).unwrap();
    assert_eq!(find(whole), find(merged));
}

#[test]
fn a_box_dropped_after_it_was_unpacked_in_the_same_commit_names_nothing() {
    let home = open_boxes();
    let (s, shelf) = shelf(&home, "w=first");
    let whole = held(&s)[0].1;
    // The brief boxes are unpacked before the seal that drops them lands.
    let plan = "~brief=b ~l<w#1 ~r<w#2 ^a<w#1 ^b<w#2";
    arrange(&s, shelf, plan, "c");
    let live = held(&s);
    let keys: Vec<_> = live.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, ["a", "b"]);
    let pin = s.pin().unwrap();
    match pin.resolve_name(whole, NameSelection::AllDescendants) {
        Ok(ResolvedName::Plural(ids)) => assert_eq!(ids.len(), 2),
        other => panic!("{other:?}"),
    }
    // `b` was never recorded, so it is new here and not restored.
    arrange(&s, shelf, &format!("{plan} late=b"), "c");
    let [_, _, (_, late)] = held(&s).try_into().unwrap();
    assert!(pin.resolve_name(late, NameSelection::Exact).is_err());
}
