//! Only the stored reference crosses the callback boundary.
use super::*;
use crate::suite::fixture::grant;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::{NameStanding, PersistentNameId};
use worth_query_host::{Grant, GrantTarget, InlineBytes, Reading, Rights};

#[derive(WorthNamingScheme)]
#[worth(scheme = "storage.shelves", entity = Shelf, role = Role, split(Side = Side))]
pub struct ShelfNames;

#[derive(WorthSchema)]
#[worth(entity = "storage.ticket", disclosed_with = Warehouse)]
pub struct Ticket {
    pub warehouse: EntityRef<Warehouse>,
    #[worth(named(standing = state))]
    pub target: PersistentNameId,
    pub state: NameStanding,
}

#[derive(WorthAction)]
#[worth(action = "storage.stock", writes(Warehouse, Shelf, Ticket))]
pub struct Stock {}

#[derive(WorthProducer)]
#[worth(producer = "storage.place", evaluation = fresh, output = u64, reads(Shelf), required, emits(Parcel))]
pub struct Place;

#[derive(WorthProducer)]
#[worth(producer = "storage.follow", evaluation = fresh, output = InlineBytes, reads(Ticket, Parcel, Shelf), required)]
pub struct Follow;

#[derive(WorthProducer)]
#[worth(producer = "storage.lookup", evaluation = fresh, output = InlineBytes, reads(Ticket, Parcel, Shelf))]
pub struct Lookup;

worth_program! {
    pub struct Inventory;
    name: "storage.inventory",
    entities: [Warehouse, Shelf, Ticket, Parcel],
    actions: [Stock],
    producers: [Place, Follow, Lookup],
    queries: [Parcels],
    naming: [ParcelNames, ShelfNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn holders(mut ids: Vec<EntityId>) -> InlineBytes {
    ids.sort();
    InlineBytes::try_new(
        ids.into_iter()
            .flat_map(EntityId::to_le_bytes)
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

fn missing() -> InlineBytes {
    InlineBytes::from_array(&[0])
}

fn answer(found: ResolvedName<EntityId>) -> InlineBytes {
    holders(match found {
        ResolvedName::Exact(id) => vec![id],
        ResolvedName::Plural(ids) => ids,
        ResolvedName::Retired { .. } => vec![],
        ResolvedName::Ambiguous { .. } => panic!("plural selection"),
    })
}

fn open(disk: &RamDisk, runs: &Arc<AtomicUsize>) -> Home<Inventory> {
    let runs = runs.clone();
    Home::<Inventory>::builder(RamMedia::new(disk), config())
        .produce_rows::<Place, Shelf>(|r, id, rows| {
            let plan = r.field(id, Shelf::PARCELS)?;
            stow(rows, r.field(id, Shelf::NUMBER)?, plan.as_str(), false)
        })
        .produce::<Follow, Ticket>(move |r, id| {
            runs.fetch_add(1, Ordering::Relaxed);
            let key = r.field(id, Ticket::TARGET)?.to_bytes();
            Ok(r.resolve_stored_name(key, NameSelection::AllDescendants)
                .map_or_else(
                    |error| InlineBytes::try_new(format!("{error:?}").into_bytes()).unwrap(),
                    answer,
                ))
        })
        .open()
        .unwrap()
        .0
}

fn lookup(
    home: &Home<Inventory>,
    s: &Session<Inventory>,
    ticket: EntityRef<Ticket>,
) -> (InlineBytes, usize) {
    let pin = s.pin().unwrap();
    let key = ticket.id().to_le_bytes();
    let rows = [ticket.id()];
    let reading = Reading::for_rows(&key, &rows).with_dynamic_reads();
    let mut calls = 0;
    let child = reading.inputs(b"child");
    let value = home
        .produce_persisted::<Lookup>(&pin, reading, |outer| {
            calls += 1;
            outer.produce::<Lookup, _, _>(child, |r| {
                calls += 1;
                let key = r.row(ticket)?.target.to_bytes();
                match r.resolve_stored_name(key, NameSelection::AllDescendants) {
                    Ok(found) => Ok(answer(found)),
                    Err(Error::Relational(e)) => {
                        let worth_relational::Error::UnknownName(id) = *e else {
                            panic!("unexpected refusal: {e:?}")
                        };
                        assert_eq!(id.to_bytes(), key);
                        Ok(missing())
                    }
                    Err(e) => Err(e),
                }
            })
        })
        .unwrap();
    (value, calls)
}

fn act<T>(
    s: &Session<Inventory>,
    f: impl FnMut(&mut worth_query_host::Draft<'_, Inventory, Stock>) -> Result<T, Error>,
) -> T {
    s.act::<Stock, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn shelf(s: &Session<Inventory>, warehouse: EntityRef<Warehouse>, plan: &str) -> EntityRef<Shelf> {
    act(s, |d| {
        d.insert(Shelf {
            warehouse,
            number: 0,
            parcels: text(plan),
            crates: text(""),
        })
    })
}

fn watch(
    s: &Session<Inventory>,
    warehouse: EntityRef<Warehouse>,
    key: [u8; 32],
) -> EntityRef<Ticket> {
    act(s, |d| {
        d.insert(
            NewTicket {
                warehouse,
                target: PersistentNameId::from_bytes(key),
            }
            .build()?,
        )
    })
}

fn parcels_now(s: &Session<Inventory>) -> Vec<EntityId> {
    s.pin()
        .unwrap()
        .query(Parcels)
        .unwrap()
        .rows()
        .iter()
        .map(|row| row.id().unwrap().id())
        .collect()
}

#[test]
fn graph_and_names_follow_a_stored_birth_through_split_reunion_and_retirement() {
    let disk = RamDisk::new();
    let runs = Arc::default();
    let mut home = open(&disk, &runs);
    let who = principal(&home, "keeper", OWNER);
    let mut s = home.session(who).unwrap();
    let warehouse = act(&s, |d| d.insert(Warehouse { revision: 0 }));
    let rack = shelf(&s, warehouse, "whole=first");
    let whole = parcels_now(&s)[0];
    let key = s
        .pin()
        .unwrap()
        .name_of(whole)
        .unwrap()
        .unwrap()
        .id()
        .to_bytes();
    let ticket = watch(&s, warehouse, key);
    let mut observed = Vec::new();
    for (plan, count) in [
        (None, 1),
        (Some("left<whole#1 right<whole#2"), 2),
        (Some("joined<left+right"), 1),
        (Some(""), 0),
    ] {
        if let Some(plan) = plan {
            act(&s, |d| d.set(rack, Shelf::PARCELS, text(plan)));
        }
        let ids = parcels_now(&s);
        assert_eq!(ids.len(), count);
        let standing = match count {
            0 => NameStanding::Retired,
            1 => NameStanding::Live,
            _ => NameStanding::Choose,
        };
        let stored = s.pin().unwrap().view(ticket).unwrap().state;
        assert_eq!(stored, standing);
        observed.push(stored);
        if count == 2 {
            act(&s, |d| d.set(warehouse, Warehouse::REVISION, 1));
            observed.push(s.pin().unwrap().view(ticket).unwrap().state);
        }
        let expected = holders(ids);
        assert_eq!(
            s.pin().unwrap().produced::<Follow, _>(ticket).unwrap(),
            Some(expected.clone())
        );
        assert_eq!(lookup(&home, &s, ticket), (expected.clone(), 2));
        drop(s);
        home.close().unwrap();
        drop(home);
        runs.store(0, Ordering::Relaxed);
        home = open(&disk, &runs);
        s = home.session(who).unwrap();
        assert_eq!(lookup(&home, &s, ticket), (expected.clone(), 0));
        assert_eq!(
            s.pin().unwrap().produced::<Follow, _>(ticket).unwrap(),
            Some(expected)
        );
        assert_eq!(runs.load(Ordering::Relaxed), 0);
    }
    let lean = include_str!("../../../../../../proofs/lean/relational/PersistentNaming.lean");
    use crate::suite::lean_vectors::{definition, numbers};
    let expected = numbers(definition(lean, "standingVector"));
    use worth_query_decl::{FieldType, Value};
    let stored: Vec<_> = observed
        .into_iter()
        .map(|s| s.to_value().unwrap())
        .collect();
    assert_eq!(
        stored,
        expected.into_iter().map(Value::UInt).collect::<Vec<_>>()
    );
}

fn birth(s: &Session<Inventory>, row: EntityRef<Shelf>) -> EntityName {
    act(s, |d| Ok(d.name_entity(row, "storage.shelves", b"root")?.0))
}

type ReadingResult = (InlineBytes, usize);

fn observe_ticket(
    home: &Home<Inventory>,
    reader: &Session<Inventory>,
    ticket: EntityRef<Ticket>,
    runs: &AtomicUsize,
) -> (InlineBytes, usize, ReadingResult, ReadingResult) {
    let value = reader
        .pin()
        .unwrap()
        .produced::<Follow, _>(ticket)
        .unwrap()
        .unwrap();
    let cold = lookup(home, reader, ticket);
    let hit = lookup(home, reader, ticket);
    (value, runs.load(Ordering::Relaxed), cold, hit)
}

fn admit_fork(
    home: &Home<Inventory>,
    reader: &Session<Inventory>,
    fork: worth_query_host::BranchId,
) {
    grant(
        home,
        ("fork", reader.principal()),
        VIEWER,
        GrantTarget::Branch(fork),
    );
}

fn hide(home: &Home<Inventory>, reader: &Session<Inventory>, private: EntityRef<Warehouse>) {
    let gov = home.governance();
    let target = GrantTarget::Entity(private.id());
    let deny = gov.grant_id(b"private");
    gov.grant(&Grant::deny(
        deny,
        reader.principal(),
        Rights::of(VIEWER),
        target,
    ))
    .unwrap();
}

#[test]
fn a_hidden_root_and_an_absent_root_have_equal_answers_and_runs_until_disclosed() {
    let runs = Arc::default();
    let home = open(&RamDisk::new(), &runs);
    let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let public = act(&s, |d| d.insert(Warehouse { revision: 0 }));
    let private = act(&s, |d| d.insert(Warehouse { revision: 1 }));
    let hidden = shelf(&s, private, "");
    let shown = shelf(&s, public, "");
    hide(&home, &reader, private);
    let fork = s.branches().create("hidden").unwrap();
    admit_fork(&home, &reader, fork);
    s.branches().switch(fork).unwrap();
    let name = birth(&s, hidden);
    let observe = |branch| {
        s.branches().switch(branch).unwrap();
        reader.branches().switch(branch).unwrap();
        runs.store(0, Ordering::Relaxed);
        let ticket = watch(&s, public, name.id().to_bytes());
        (ticket, observe_ticket(&home, &reader, ticket, &runs))
    };
    let (absent, baseline) = observe(MAIN);
    assert!(!baseline.0.as_bytes().is_empty());
    assert_eq!(
        (baseline.1, &baseline.2, &baseline.3),
        (1, &(missing(), 2), &(missing(), 0))
    );
    assert_eq!(birth(&s, shown), name);
    assert_eq!(
        lookup(&home, &reader, absent),
        (holders(vec![shown.id()]), 2)
    );
    assert_eq!(
        reader.pin().unwrap().produced::<Follow, _>(absent).unwrap(),
        Some(holders(vec![shown.id()]))
    );
    let (ticket, withheld) = observe(fork);
    assert_eq!(withheld, baseline);
    let gov = home.governance();
    gov.revoke(GrantTarget::Entity(private.id()), gov.grant_id(b"private"))
        .unwrap();
    assert_eq!(
        lookup(&home, &reader, ticket),
        (holders(vec![hidden.id()]), 2)
    );
    // An audience grant cannot change the producer's disclosure class.
    assert_eq!(runs.load(Ordering::Relaxed), 1);
    let private_ticket = watch(&s, private, name.id().to_bytes());
    assert_eq!(
        reader
            .pin()
            .unwrap()
            .produced::<Follow, _>(private_ticket)
            .unwrap(),
        Some(holders(vec![hidden.id()]))
    );
    assert_eq!(runs.load(Ordering::Relaxed), 2);
}

#[test]
fn adding_a_withheld_split_sibling_changes_neither_bytes_nor_callbacks() {
    let runs = Arc::default();
    let home = open(&RamDisk::new(), &runs);
    let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let public = act(&s, |d| d.insert(Warehouse { revision: 0 }));
    let private = act(&s, |d| d.insert(Warehouse { revision: 1 }));
    let hidden = shelf(&s, private, "");
    let [root, a, b] = std::array::from_fn(|_| shelf(&s, public, ""));
    let name = birth(&s, root);
    hide(&home, &reader, private);
    let ticket = watch(&s, public, name.id().to_bytes());
    let fork = s.branches().create("third").unwrap();
    admit_fork(&home, &reader, fork);
    let observe = |third| {
        runs.store(0, Ordering::Relaxed);
        let mut parts = vec![(Side { index: 1 }, a), (Side { index: 2 }, b)];
        if third {
            parts.push((Side { index: 3 }, hidden));
        }
        let children = act(&s, |d| {
            d.split_entity::<ShelfNames, _>(name, Role::Side, &parts)
        });
        (children, observe_ticket(&home, &reader, ticket, &runs))
    };
    let (_, baseline) = observe(false);
    let visible = holders(vec![a.id(), b.id()]);
    assert_eq!(
        baseline,
        (visible.clone(), 1, (visible.clone(), 2), (visible, 0))
    );
    s.branches().switch(fork).unwrap();
    reader.branches().switch(fork).unwrap();
    let (children, withheld) = observe(true);
    assert_eq!(baseline, withheld);
    let gov = home.governance();
    gov.revoke(GrantTarget::Entity(private.id()), gov.grant_id(b"private"))
        .unwrap();
    assert_eq!(
        lookup(&home, &reader, ticket),
        (holders(vec![a.id(), b.id(), hidden.id()]), 2)
    );
    let [c, d] = std::array::from_fn(|_| shelf(&s, public, ""));
    act(&s, |w| {
        w.split_entity::<ShelfNames, _>(
            children[2],
            Role::Side,
            &[(Side { index: 4 }, c), (Side { index: 5 }, d)],
        )
    });
    assert_eq!(
        reader.pin().unwrap().produced::<Follow, _>(ticket).unwrap(),
        Some(holders(vec![a.id(), b.id(), c.id(), d.id()]))
    );
    assert_eq!(runs.load(Ordering::Relaxed), 2);
}
