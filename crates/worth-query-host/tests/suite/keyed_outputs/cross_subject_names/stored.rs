//! Only the stored reference crosses the callback boundary.
use super::*;
use crate::suite::fixture::grant;
use crate::suite::one_job::{runs as executions, SaveOnce};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::{NameStanding, NamedRef, NoRefusal};

use super::confined::packed_ids as holders;
use worth_query_decl::Rights;
use worth_query_host::{Confined, Demanded, Grant, GrantTarget, RawBytes, SnapshotRead};

#[derive(WorthNamingScheme)]
#[worth(scheme = "storage.shelves", entity = Shelf, role = Role, split(Side = Side))]
pub struct ShelfNames;

#[derive(WorthSchema)]
#[worth(entity = "storage.ticket", disclosed_with = Warehouse)]
pub struct Ticket {
    pub warehouse: EntityRef<Warehouse>,
    #[worth(on_broken = ask, standing = state)]
    pub target: Option<NamedRef<ParcelNames>>,
    pub state: Option<NameStanding>,
    #[worth(on_broken = ask, standing = shelf_state)]
    pub shelf: Option<NamedRef<ShelfNames>>,
    pub shelf_state: Option<NameStanding>,
}

#[derive(WorthSchema)]
#[worth(entity = "storage.order", disclosed_with = Warehouse, via = buyer)]
pub struct Order {
    pub buyer: EntityRef<Warehouse>,
    #[worth(link = Supplies)]
    pub supplier: EntityRef<Warehouse>,
    #[worth(within = supplier, on_broken = ask, standing = state)]
    pub item: NamedRef<ParcelNames>,
    pub state: NameStanding,
}

#[derive(WorthSchema)]
#[worth(relation = "storage.supplies", from = Order, to = Warehouse, max_out = 1, on_delete = block, target_ability = Read)]
pub struct Supplies;

#[derive(WorthAction)]
#[worth(
    action = "storage.stock",
    writes(Warehouse, Shelf, Ticket, Order, Supplies)
)]
pub struct Stock {}

#[derive(WorthProducer)]
#[worth(producer = "storage.place", subject = Shelf, output = u64, emits(Parcel), reads(Shelf::{NUMBER, PARCELS}))]
pub struct Place;

#[derive(WorthProducer)]
#[worth(names(ParcelNames, ShelfNames), producer = "storage.follow", subject = Ticket, output = RawBytes, reads(Ticket::{SHELF, TARGET}, Parcel::SHELF, Shelf::{NUMBER, PARCELS}))]
pub struct Follow;

/// The holders a ticket's name leads to, or what another such lookup found.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "storage.following")]
pub struct Following {
    ticket: EntityRef<Ticket>,
    through_another: bool,
}

impl WorthQuestion for Following {}

#[derive(WorthProducer)]
#[worth(producer = "storage.lookup", evaluation = fresh, question = Following, output = RawBytes, reads(Ticket::{SHELF, TARGET}, Parcel::SHELF, Shelf::{NUMBER, PARCELS}), uses(Lookup))]
pub struct Lookup;

#[derive(worth_query_decl::WorthReferenceGate)]
#[worth(gate = "plan.references")]
pub struct ReferencesGate;
pub struct Release;
impl worth_query_decl::WorthBranchPolicy for Release {
    const POLICY: worth_query_decl::BranchPolicyDecl = worth_query_decl::BranchPolicyDecl::new(
        "plan.release",
        &[worth_query_decl::BranchGateDecl::reference::<ReferencesGate>()],
        &[],
    );
}

worth_program! {
    pub struct Inventory;
    name: "storage.inventory",
    entities: [Warehouse, Shelf, Ticket, Parcel, Order], relations: [Supplies],
    actions: [Stock],
    producers: [Place, Follow, Lookup],
    queries: [Parcels],
    naming: [ParcelNames, ShelfNames], policies: [Release],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn missing() -> RawBytes {
    RawBytes::from_array(&[0])
}

fn answer(found: ResolvedName<EntityId>) -> RawBytes {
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
        .produce_rows::<Place>(|r, id, rows| {
            let plan = r.field(id, Shelf::PARCELS)?;
            Ok(stow(
                rows,
                r.field(id, Shelf::NUMBER)?,
                plan.as_str(),
                false,
            )?)
        })
        .produce::<Follow>(move |r, id| {
            runs.fetch_add(1, Ordering::Relaxed);
            let all = NameSelection::AllDescendants;
            let found = if let Some(target) = r.field(id, Ticket::TARGET)? {
                r.resolve_stored_name::<ParcelNames>(target.id().to_bytes(), all)
            } else {
                let shelf = r.field(id, Ticket::SHELF)?.unwrap();
                r.resolve_stored_name::<ShelfNames>(shelf.id().to_bytes(), all)
            };
            Ok(found.map_or_else(
                |error| RawBytes::try_new(format!("{error:?}").into_bytes()).unwrap(),
                answer,
            ))
        })
        .recipe::<Lookup>(look_up)
        .open()
        .unwrap()
        .0
}

fn look_up(
    r: &Confined<'_, Inventory, Lookup>,
    asked: &Following,
) -> Result<RawBytes, Demanded<NoRefusal>> {
    if asked.through_another {
        let through_another = false;
        let ticket = asked.ticket;
        let child = r.ask::<Lookup>(&Following {
            ticket,
            through_another,
        })?;
        return Ok(crate::suite::fixture::answered(child));
    }
    let row = r.row(asked.ticket)?;
    let target = row.target.map(NamedRef::id);
    let key = target.or(row.shelf.map(NamedRef::id)).unwrap().to_bytes();
    match r.resolve_stored_name(key, NameSelection::AllDescendants) {
        Ok(found) => Ok(answer(found)),
        Err(Error::Relational(e)) => {
            let worth_relational::Error::UnknownName(id) = *e else {
                panic!("unexpected refusal: {e:?}")
            };
            assert_eq!(id.to_bytes(), key);
            Ok(missing())
        }
        Err(e) => Err(e.into()),
    }
}

/// What a lookup through another answers, and how many of both ran.
fn lookup(
    home: &Home<Inventory>,
    s: &Session<Inventory>,
    ticket: EntityRef<Ticket>,
) -> ReadingResult {
    let pin = s.pin().unwrap();
    let asked = Following {
        ticket,
        through_another: true,
    };
    let save = || home.save::<Lookup>(&pin, asked).unwrap();
    executions::<_, Lookup, _>(home, &pin, save)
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
    target: Option<NamedRef<ParcelNames>>,
    shelf: Option<NamedRef<ShelfNames>>,
) -> EntityRef<Ticket> {
    act(s, |d| {
        d.insert(
            NewTicket {
                warehouse,
                target,
                shelf,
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
        .named::<ParcelNames>(EntityRef::new(whole).unwrap())
        .unwrap();
    let ticket = watch(&s, warehouse, Some(key), None);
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
        let stored = s.pin().unwrap().view(ticket).unwrap().state.unwrap();
        assert_eq!(stored, standing);
        observed.push(stored);
        if count == 2 {
            act(&s, |d| d.set(warehouse, Warehouse::REVISION, 1));
            observed.push(s.pin().unwrap().view(ticket).unwrap().state.unwrap());
        }
        let expected = holders(ids);
        assert_eq!(
            s.pin().unwrap().produced::<Follow>(ticket).unwrap(),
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
            s.pin().unwrap().produced::<Follow>(ticket).unwrap(),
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

type ReadingResult = (RawBytes, u64);

fn observe_ticket(
    home: &Home<Inventory>,
    reader: &Session<Inventory>,
    ticket: EntityRef<Ticket>,
    runs: &AtomicUsize,
) -> (RawBytes, usize, ReadingResult, ReadingResult) {
    let value = reader
        .pin()
        .unwrap()
        .produced::<Follow>(ticket)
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
    let target = GrantTarget::Entity(private.id());
    let deny = worth_query_host::grant_named(b"private");
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            deny,
            reader.principal(),
            Rights::of(VIEWER),
            target,
        ))
    })
    .unwrap();
}

#[test]
fn foreign_and_absent_roots_refuse_assignment_before_any_callback() {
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
    let target = s.pin().unwrap().named::<ShelfNames>(hidden).unwrap();
    let refuse = |branch| {
        s.branches().switch(branch).unwrap();
        s.act::<Stock, _>(Run::Fresh, s.principal(), None, |d| {
            d.insert(
                NewTicket {
                    warehouse: public,
                    target: None,
                    shelf: Some(target),
                }
                .build()?,
            )
        })
        .and_then(Acted::executed)
        .unwrap_err()
        .to_string()
    };
    assert_eq!(refuse(MAIN), refuse(fork));
    assert_eq!(runs.load(Ordering::Relaxed), 0);
    assert!(reader.pin().unwrap().named::<ShelfNames>(hidden).is_err());
    let _ = (shown, name);
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Entity(private.id()),
            worth_query_host::grant_named(b"private"),
        )
    })
    .unwrap();
    reader.branches().switch(fork).unwrap();
    let private_ticket = watch(&s, private, None, Some(target));
    assert_eq!(
        reader
            .pin()
            .unwrap()
            .produced::<Follow>(private_ticket)
            .unwrap(),
        Some(holders(vec![hidden.id()]))
    );
    assert_eq!(runs.load(Ordering::Relaxed), 1);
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
    let ticket = watch(
        &s,
        public,
        None,
        Some(s.pin().unwrap().named::<ShelfNames>(root).unwrap()),
    );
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
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Entity(private.id()),
            worth_query_host::grant_named(b"private"),
        )
    })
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
        reader.pin().unwrap().produced::<Follow>(ticket).unwrap(),
        Some(holders(vec![a.id(), b.id(), c.id(), d.id()]))
    );
    assert_eq!(runs.load(Ordering::Relaxed), 2);
}

#[test]
fn a_new_standing_waits_for_the_parcel_writer_to_finish_retiring_its_target() {
    let home = open(&RamDisk::new(), &Arc::default());
    let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let supplier = act(&s, |d| d.insert(Warehouse { revision: 0 }));
    let buyer = act(&s, |d| d.insert(Warehouse { revision: 1 }));
    let rack = shelf(&s, supplier, "whole=first");
    let holder = EntityRef::new(parcels_now(&s)[0]).unwrap();
    let item = s.pin().unwrap().named::<ParcelNames>(holder).unwrap();
    let (order, receipt) = s
        .act::<Stock, _>(Run::Fresh, s.principal(), None, |d| {
            let order = d.insert(
                NewOrder {
                    buyer,
                    supplier,
                    item,
                }
                .build()?,
            )?;
            d.set(rack, Shelf::PARCELS, text(""))?;
            Ok(order)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        s.pin().unwrap().view(order).unwrap().state,
        NameStanding::Retired
    );
    // Place once, then the standing once, without an opening-head evaluation.
    assert_eq!(receipt.derived().evaluated, 2);
}

#[test]
fn two_buyers_follow_the_destination_holder_after_independent_emission() {
    use worth_query_host::Picked;
    let home = open(&RamDisk::new(), &Arc::default());
    let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let supplier = act(&s, |d| d.insert(Warehouse { revision: 0 }));
    let rack = shelf(&s, supplier, "");
    let fork = s.branches().create("independent").unwrap();
    let buy = |branch| {
        s.branches().switch(branch).unwrap();
        act(&s, |d| d.set(rack, Shelf::PARCELS, text("whole=first")));
        let holder = EntityRef::new(parcels_now(&s)[0]).unwrap();
        let item = s.pin().unwrap().named::<ParcelNames>(holder).unwrap();
        let order = act(&s, |d| {
            let buyer = d.insert(Warehouse { revision: 1 })?;
            d.insert(
                NewOrder {
                    buyer,
                    supplier,
                    item,
                }
                .build()?,
            )
        });
        (order, holder)
    };
    let (imported, source) = buy(fork);
    let (local, destination) = buy(MAIN);
    assert_ne!(source, destination);
    let review = s.branches().review(fork).unwrap();
    assert!(!review.fast_forward());
    assert!(review.conflicts().is_empty());
    s.branches().merge_branch(fork, None, None).unwrap();
    assert_eq!(parcels_now(&s), [destination.id()]);
    let pin = s.pin().unwrap();
    for order in [local, imported] {
        assert_eq!(
            pin.picked(order, Order::ITEM).unwrap(),
            Picked::Holder(destination)
        );
        let buyer = pin.view(order).unwrap().buyer;
        assert!(pin
            .broken_references::<ReferencesGate, _>(buyer)
            .unwrap()
            .is_empty());
    }
}

#[test]
fn reused_parent_key_across_subjects_starts_a_fresh_split() {
    use worth_query_host::Picked;
    for keep_side in [false, true] {
        for position in 0..3 {
            let home = open(&RamDisk::new(), &Arc::default());
            let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
            let warehouse = act(&s, |d| d.insert(Warehouse { revision: 0 }));
            // Vary which allocated subject supplies the parent independently
            // of the order in which the plans are submitted.
            let mut racks =
                [0, 1, 2].map(|i| shelf(&s, warehouse, if i == position { "w=first" } else { "" }));
            racks.rotate_left(position);
            let plan = |entries: [&str; 3]| {
                act(&s, |d| {
                    for (rack, entry) in racks.into_iter().zip(entries) {
                        d.set(rack, Shelf::PARCELS, text(entry))?;
                    }
                    Ok(())
                })
            };
            let picks = || {
                parcels_now(&s)
                    .into_iter()
                    .map(|id| {
                        let target = s
                            .pin()
                            .unwrap()
                            .named::<ParcelNames>(EntityRef::new(id).unwrap())
                            .unwrap();
                        (target, watch(&s, warehouse, Some(target), None))
                    })
                    .collect::<Vec<_>>()
            };
            plan(["", "a<w#1", "b<w#2"]);
            let old = picks();
            assert_eq!(old.len(), 2);
            plan(["w=second", "", ""]);
            let second = picks()[0].1;
            plan(if keep_side {
                ["b<w#2", "a<w#1", ""]
            } else {
                ["", "a<w#1", "b<w#2"]
            });
            let pin = s.pin().unwrap();
            let Picked::Choose(parts) = pin.picked(second, Ticket::TARGET).unwrap() else {
                panic!("the replacement parent must split into its own two children")
            };
            assert_eq!(parts.len(), 2);
            for (name, ticket) in old {
                assert_eq!(pin.picked(ticket, Ticket::TARGET).unwrap(), Picked::Gone);
                assert!(parts
                    .iter()
                    .all(|&row| pin.named::<ParcelNames>(row).unwrap() != name));
            }
        }
    }
}
