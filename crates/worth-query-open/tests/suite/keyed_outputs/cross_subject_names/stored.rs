//! Only the stored reference crosses the callback boundary.
use super::*;
use crate::suite::fixture::grant;
use crate::suite::one_job::{runs as executions, SaveOnce};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::lowering::NoRefusal;
use worth_query_decl::{NameStanding, NamedRef};
use worth_query_ops::OpsDraftAdvancedExt;
use worth_query_ops::OpsReadExt;

use super::confined::packed_ids as holders;
use worth_query_decl::Rights;
use worth_query_host::{Confined, Demanded, Grant, GrantTarget, RawBytes, SnapshotRead};

#[derive(WorthNamingScheme)]
#[worth(name = "storage.shelves", entity = Shelf, role = Role, split(Side = Side))]
pub struct ShelfNames;

#[derive(WorthEntity)]
#[worth(name = "storage.ticket", disclosed_with = Warehouse)]
pub struct Ticket {
    pub warehouse: EntityRef<Warehouse>,
    #[worth(on_broken = ask, standing = state)]
    pub target: Option<NamedRef<ParcelNames>>,
    pub state: Option<NameStanding>,
    #[worth(on_broken = ask, standing = shelf_state)]
    pub shelf: Option<NamedRef<ShelfNames>>,
    pub shelf_state: Option<NameStanding>,
}

#[derive(WorthEntity)]
#[worth(name = "storage.order", disclosed_with = Warehouse, via = buyer)]
pub struct Order {
    pub buyer: EntityRef<Warehouse>,
    #[worth(link = Supplies)]
    pub supplier: EntityRef<Warehouse>,
    #[worth(within = supplier, on_broken = ask, standing = state)]
    pub item: NamedRef<ParcelNames>,
    pub state: NameStanding,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.supplies", from = Order, to = Warehouse, max_out = 1, on_delete = block, target_ability = Read)]
pub struct Supplies;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "storage.inventory_op")]
#[repr(u8)]
pub enum InventoryOp {
    InsertWarehouse {
        revision: u64,
    } = 1,
    SetWarehouseRevision {
        warehouse: EntityRef<Warehouse>,
        revision: u64,
    } = 2,
    InsertShelf {
        warehouse: EntityRef<Warehouse>,
        parcels: BoundedString<2048>,
    } = 3,
    SetShelfParcels {
        shelf: EntityRef<Shelf>,
        parcels: BoundedString<2048>,
    } = 4,
    InsertTicket {
        warehouse: EntityRef<Warehouse>,
        target: Option<NamedRef<ParcelNames>>,
        shelf: Option<NamedRef<ShelfNames>>,
    } = 5,
    NameShelfRoot {
        shelf: EntityRef<Shelf>,
    } = 6,
    SplitShelf {
        name_bytes: RawBytes,
        indices: Vec<u64>,
        shelves: Vec<EntityRef<Shelf>>,
    } = 7,
    InsertOrderAndClearShelf {
        buyer: EntityRef<Warehouse>,
        supplier: EntityRef<Warehouse>,
        item: NamedRef<ParcelNames>,
        rack: EntityRef<Shelf>,
    } = 8,
    InsertBuyerAndOrder {
        supplier: EntityRef<Warehouse>,
        item: NamedRef<ParcelNames>,
    } = 9,
}

#[derive(Debug, Default)]
pub struct InventoryOut {
    pub warehouses: Vec<EntityRef<Warehouse>>,
    pub shelves: Vec<EntityRef<Shelf>>,
    pub tickets: Vec<EntityRef<Ticket>>,
    pub orders: Vec<EntityRef<Order>>,
    pub names: Vec<EntityName>,
}

#[worth_query_host::action(
    name = "storage.stock",
    writes(Warehouse, Shelf, Ticket, Order, Supplies)
)]
pub fn stock(
    d: &mut worth_query_host::Draft<'_, Inventory, Stock>,
    ops: worth_query_decl::BoundedVec<InventoryOp, 4096>,
) -> Result<InventoryOut, Error> {
    let mut out = InventoryOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            InventoryOp::InsertWarehouse { revision } => {
                out.warehouses.push(d.insert(Warehouse { revision })?);
            }
            InventoryOp::SetWarehouseRevision {
                warehouse,
                revision,
            } => d.set(warehouse, Warehouse::REVISION, revision)?,
            InventoryOp::InsertShelf { warehouse, parcels } => {
                out.shelves.push(d.insert(Shelf {
                    warehouse,
                    number: 0,
                    parcels,
                    crates: text(""),
                })?);
            }
            InventoryOp::SetShelfParcels { shelf, parcels } => {
                d.set(shelf, Shelf::PARCELS, parcels)?;
            }
            InventoryOp::InsertTicket {
                warehouse,
                target,
                shelf,
            } => {
                out.tickets.push(
                    d.insert(
                        NewTicket {
                            warehouse,
                            target,
                            shelf,
                        }
                        .build()?,
                    )?,
                );
            }
            InventoryOp::NameShelfRoot { shelf } => {
                out.names
                    .push(d.name_entity(shelf, "storage.shelves", b"root")?.0);
            }
            InventoryOp::SplitShelf {
                name_bytes,
                indices,
                shelves,
            } => {
                let name = d.verify_name(name_bytes.as_bytes().try_into().unwrap())?;
                let parts: Vec<_> = indices
                    .into_iter()
                    .zip(shelves)
                    .map(|(index, shelf)| (Side { index }, shelf))
                    .collect();
                out.names
                    .extend(d.split_entity::<ShelfNames, _>(name, Role::Side, &parts)?);
            }
            InventoryOp::InsertOrderAndClearShelf {
                buyer,
                supplier,
                item,
                rack,
            } => {
                out.orders.push(
                    d.insert(
                        NewOrder {
                            buyer,
                            supplier,
                            item,
                        }
                        .build()?,
                    )?,
                );
                d.set(rack, Shelf::PARCELS, text(""))?;
            }
            InventoryOp::InsertBuyerAndOrder { supplier, item } => {
                let buyer = d.insert(Warehouse { revision: 1 })?;
                out.orders.push(
                    d.insert(
                        NewOrder {
                            buyer,
                            supplier,
                            item,
                        }
                        .build()?,
                    )?,
                );
            }
        }
    }
    Ok(out)
}

#[derive(WorthProducer)]
#[worth(name = "storage.place", subject = Shelf, output = u64, emits(Parcel), reads(Shelf::{NUMBER, PARCELS}))]
pub struct Place;

#[derive(WorthProducer)]
#[worth(names(ParcelNames, ShelfNames), name = "storage.follow", subject = Ticket, output = RawBytes, reads(Ticket::{SHELF, TARGET}, Parcel::SHELF, Shelf::{NUMBER, PARCELS}))]
pub struct Follow;

/// The holders a ticket's name leads to, or what another such lookup found.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "storage.following")]
pub struct Following {
    ticket: EntityRef<Ticket>,
    through_another: bool,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "storage.lookup", question = Following, output = RawBytes, reads(Ticket::{SHELF, TARGET}, Parcel::SHELF, Shelf::{NUMBER, PARCELS}), uses(Lookup), memo = none)]
pub struct Lookup;

#[derive(worth_query_decl::WorthReferenceGate)]
#[worth(name = "plan.references")]
pub struct ReferencesGate;
pub struct Release;
impl ::worth_query_decl::__macro::WorthDeclaration for Release {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl worth_query_decl::lowering::WorthBranchPolicy for Release {
    const POLICY: worth_query_decl::lowering::BranchPolicyDecl =
        worth_query_decl::lowering::BranchPolicyDecl::new(
            "plan.release",
            &[worth_query_decl::lowering::BranchGateDecl::reference::<
                ReferencesGate,
            >()],
            &[],
        );
}

worth_program! {
    pub struct Inventory;
    name: "storage.inventory",





    declare: [Release, Warehouse, Shelf, Ticket, Parcel, Order, Place, Follow, Stock, ParcelNames, ShelfNames, Parcels, Lookup, Supplies],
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
    worth_query_open::HomeBuilder::<Inventory>::new(RamMedia::new(disk), config())
        .bind_row_producer::<Place>(|r, id, rows| {
            let plan = r.read_field(id, Shelf::PARCELS)?;
            Ok(stow(
                rows,
                r.read_field(id, Shelf::NUMBER)?,
                plan.as_str(),
                false,
            )?)
        })
        .bind_producer::<Follow>(move |r, id| {
            runs.fetch_add(1, Ordering::Relaxed);
            let all = NameSelection::AllDescendants;
            let found = if let Some(target) = r.read_field(id, Ticket::TARGET)? {
                r.resolve_stored_name::<ParcelNames>(target.id().to_bytes(), all)
            } else {
                let shelf = r.read_field(id, Ticket::SHELF)?.unwrap();
                r.resolve_stored_name::<ShelfNames>(shelf.id().to_bytes(), all)
            };
            Ok(found.map_or_else(
                |error| RawBytes::try_new(format!("{error:?}").into_bytes()).unwrap(),
                answer,
            ))
        })
        .bind_recipe::<Lookup>(look_up)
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
        Err(ref err)
            if matches!(
                worth_query_runtime::error_inner(err),
                worth_query_runtime::ErrorInner::Relational(_)
            ) =>
        {
            let worth_query_runtime::ErrorInner::Relational(e) =
                worth_query_runtime::error_inner(err)
            else {
                unreachable!()
            };
            let worth_relational::Error::UnknownName(id) = **e else {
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

fn act(s: &Session<Inventory>, ops: Vec<InventoryOp>) -> InventoryOut {
    s.act(Run::fresh(Stock {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap()
    .0
}

fn shelf(s: &Session<Inventory>, warehouse: EntityRef<Warehouse>, plan: &str) -> EntityRef<Shelf> {
    act(
        s,
        vec![InventoryOp::InsertShelf {
            warehouse,
            parcels: text(plan),
        }],
    )
    .shelves[0]
}

fn watch(
    s: &Session<Inventory>,
    warehouse: EntityRef<Warehouse>,
    target: Option<NamedRef<ParcelNames>>,
    shelf: Option<NamedRef<ShelfNames>>,
) -> EntityRef<Ticket> {
    act(
        s,
        vec![InventoryOp::InsertTicket {
            warehouse,
            target,
            shelf,
        }],
    )
    .tickets[0]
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
    let warehouse = act(&s, vec![InventoryOp::InsertWarehouse { revision: 0 }]).warehouses[0];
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
            act(
                &s,
                vec![InventoryOp::SetShelfParcels {
                    shelf: rack,
                    parcels: text(plan),
                }],
            );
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
            act(
                &s,
                vec![InventoryOp::SetWarehouseRevision {
                    warehouse,
                    revision: 1,
                }],
            );
            observed.push(s.pin().unwrap().view(ticket).unwrap().state.unwrap());
        }
        let expected = holders(ids);
        assert_eq!(
            s.pin().unwrap().output::<Follow>(ticket).unwrap(),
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
            s.pin().unwrap().output::<Follow>(ticket).unwrap(),
            Some(expected)
        );
        assert_eq!(runs.load(Ordering::Relaxed), 0);
    }
    let lean = include_str!("../../../../../../proofs/lean/relational/PersistentNaming.lean");
    use crate::suite::lean_vectors::{definition, numbers};
    let expected = numbers(definition(lean, "standingVector"));
    use worth_query_decl::lowering::{FieldType, Value};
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
    act(s, vec![InventoryOp::NameShelfRoot { shelf: row }]).names[0]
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
        .output::<Follow>(ticket)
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

mod references;
