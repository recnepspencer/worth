//! A scan and separate point reads must agree even when two suppliers
//! share a region and only one path denies access to sensitive fields.
use worth_query_decl::lowering::{ChangedKey, Disclosed, Follow, WorthInvariant};
use worth_query_decl::FollowPath;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, RebacPolicy, Rights, Scope, ScopeRows,
    Violation, WorthEntity, WorthQuery,
};
use worth_query_host::{Acted, Draft, Error, Grant, GrantTarget, Run, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsCommittedExt;

use super::fixture::{config, entrant, grant, principal, EDITOR};

mod withheld_owner;

#[derive(WorthEntity)]
#[worth(name = "catalog.entry")]
pub struct Entry {
    pub sku: i64,
    pub active: bool,
    pub price: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "catalog.parent", from = Entry, to = Entry)]
pub struct Parent;

#[derive(WorthQuery)]
#[worth(name = "catalog.entries", from = Entry, public, order_by(sku))]
pub struct Entries;

#[derive(WorthEntity)]
#[worth(name = "catalog.order")]
pub struct Order {
    pub pending: bool,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "catalog.orders", from = Order, to = Entry)]
pub struct Orders;

#[derive(WorthEntity)]
#[worth(name = "catalog.lot", disclosed_with = Entry)]
pub struct Lot {
    pub parent: EntityRef<Entry>,
    pub units: i64,
    #[worth(derived = "units * parent.price")]
    pub value: i64,
}

const SUPPLIERS: FollowPath<Order, Entry> =
    FollowPath::targets::<Orders>().then_targets::<Parent>();
pub struct Active;

impl ::worth_query_decl::__macro::WorthDeclaration for Active {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for Active {
    const NAME: &'static str = "catalog.active";
    type Entity = Order;
    const FOLLOWS: &'static [Follow<Order>] = &[SUPPLIERS.follow()];

    fn prepare_scope(_: ChangedKey<'_, Order>) -> Scope<Order> {
        Scope::table()
    }

    fn check(_: &Scope<Order>, orders: ScopeRows<'_, Order>) -> Result<(), Violation> {
        for order in orders.iter() {
            let suppliers = order.reached(SUPPLIERS)?;
            if suppliers.len() != 1 {
                return Err(Violation::new("expected one distinct supplier"));
            }
            if order.get(Order::PENDING)?
                && suppliers.any(|supplier| Ok(!supplier.get(Entry::ACTIVE)?))?
            {
                return Err(Violation::new("inactive supplier"));
            }
        }
        Ok(())
    }
}

#[worth_query_host::action(name = "catalog.seed_graph", writes(Entry, Parent))]
pub fn seed_graph(
    w: &mut Draft<'_, Catalog, SeedGraph>,
    hidden_cost: i64,
) -> Result<Vec<EntityRef<Entry>>, Error> {
    let mut ids = Vec::new();
    for sku in 0..7 {
        let cost = if matches!(sku, 2 | 4 | 5 | 6) {
            hidden_cost
        } else {
            sku * 10
        };
        ids.push(w.insert(Entry {
            sku,
            cost,
            active: true,
            price: 3,
        })?);
    }
    for (child, parent) in [
        (1, 0),
        (2, 0),
        (3, 1),
        (4, 1),
        (4, 2),
        (5, 2),
        (2, 5),
        (6, 1),
    ] {
        w.relate::<Parent>(ids[child], ids[parent])?;
    }
    Ok(ids)
}

#[worth_query_host::action(
    name = "catalog.seed_orders",
    writes(Entry, Parent, Order, Orders, Lot)
)]
pub fn seed_orders(
    w: &mut Draft<'_, Catalog, SeedOrders>,
) -> Result<
    (
        EntityRef<Entry>,
        EntityRef<Entry>,
        EntityRef<Order>,
        Vec<EntityRef<Lot>>,
    ),
    Error,
> {
    let entry = |sku| Entry {
        sku,
        active: true,
        price: 3,
        cost: 1,
    };
    let vendor = w.insert(entry(0))?;
    let item = w.insert(entry(1))?;
    let other = w.insert(entry(2))?;
    w.relate::<Parent>(item, vendor)?;
    w.relate::<Parent>(other, vendor)?;
    let pending = w.insert(Order { pending: true })?;
    let closed = w.insert(Order { pending: false })?;
    for order in [pending, closed] {
        w.relate::<Orders>(order, item)?;
        w.relate::<Orders>(order, other)?;
    }
    let mut lots = Vec::new();
    for units in [2, 3] {
        lots.push(w.insert(Lot {
            parent: item,
            units,
            value: 0,
        })?);
    }
    Ok((vendor, item, pending, lots))
}

#[worth_query_host::action(name = "catalog.deactivate_vendor", writes(Entry, Order))]
pub fn deactivate_vendor(
    w: &mut Draft<'_, Catalog, DeactivateVendor>,
    pending: EntityRef<Order>,
    item: EntityRef<Entry>,
    vendor: EntityRef<Entry>,
    close: bool,
) -> Result<(), Error> {
    if close {
        w.set(pending, Order::PENDING, false)?;
    }
    w.set(item, Entry::PRICE, 7)?;
    w.set(vendor, Entry::ACTIVE, false)
}

#[worth_query_host::action(name = "catalog.seed_owner_lot", writes(Entry, Lot))]
pub fn seed_owner_lot(
    w: &mut Draft<'_, Catalog, SeedOwnerLot>,
) -> Result<(EntityRef<Entry>, EntityRef<Entry>, EntityRef<Lot>), Error> {
    let entry = |sku| Entry {
        sku,
        active: true,
        price: 3,
        cost: 1,
    };
    let owner = w.insert(entry(0))?;
    let supplier = w.insert(entry(1))?;
    let lot = w.insert(Lot {
        parent: owner,
        units: 2,
        value: 0,
    })?;
    Ok((owner, supplier, lot))
}

#[worth_query_host::action(name = "catalog.delete_lot_and_link", writes(Lot, Parent))]
pub fn delete_lot_and_link(
    w: &mut Draft<'_, Catalog, DeleteLotAndLink>,
    lot: EntityRef<Lot>,
    owner: EntityRef<Entry>,
    supplier: EntityRef<Entry>,
) -> Result<(), Error> {
    w.delete(lot)?;
    w.relate::<Parent>(owner, supplier)
}

worth_program! {
    pub struct Catalog;
    name: "catalog",




    declare: [
        Active, Entry, Order, Lot,
        SeedGraph, SeedOrders, DeactivateVendor, SeedOwnerLot, DeleteLotAndLink,
        Entries, Parent, Orders
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new().inherit_through::<Parent>()),
}

fn observed(hidden_cost: i64) -> Vec<(i64, Disclosed<i64>)> {
    let home =
        worth_query_open::HomeBuilder::<Catalog>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (ids, _) = editor
        .act(Run::fresh(SeedGraph { hidden_cost }))
        .and_then(Acted::executed)
        .unwrap();
    let reader = entrant(&home, "viewer");
    grant(
        &home,
        ("region", reader),
        &[Ability::Read, Ability::ReadSensitive],
        GrantTarget::Entity(ids[0].id()),
    );
    for (at, ability) in [(2, Ability::ReadSensitive), (6, Ability::Read)] {
        home.govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(&[at]),
                reader,
                Rights::of(&[ability]),
                GrantTarget::Entity(ids[usize::from(at)].id()),
            ))
        })
        .unwrap();
    }
    let pin = home.session(reader).unwrap().pin().unwrap();
    let page = pin.query(Entries).unwrap();
    assert!(!pin.exists(ids[6]).unwrap());
    page.rows()
        .iter()
        .map(|row| {
            let point = pin.view(row.id().unwrap()).unwrap();
            let scanned = row.view().unwrap();
            assert_eq!((point.sku, point.cost), (scanned.sku, scanned.cost));
            (scanned.sku, scanned.cost)
        })
        .collect()
}

#[test]
fn diamonds_and_cycles_match_fresh_reads_in_both_withheld_worlds() {
    let seen = observed(7);
    assert_eq!(
        seen,
        [
            (0, Disclosed::Present(0)),
            (1, Disclosed::Present(10)),
            (2, Disclosed::Withheld),
            (3, Disclosed::Present(30)),
            (4, Disclosed::Withheld),
            (5, Disclosed::Withheld)
        ]
    );
    assert_eq!(observed(999), seen);
}

#[test]
fn pending_orders_reject_a_shared_supplier_change_and_roll_back_lot_values() {
    let home =
        worth_query_open::HomeBuilder::<Catalog>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let ((vendor, item, pending, lots), _) = editor
        .act(Run::fresh(SeedOrders {}))
        .and_then(Acted::executed)
        .unwrap();
    let change = |close| {
        editor
            .act(Run::fresh(DeactivateVendor {
                pending,
                item,
                vendor,
                close,
            }))
            .and_then(Acted::executed)
    };
    let head = editor.pin().unwrap().commit();
    assert!(
        matches!(change(false), Err(ref e) if e.invariant().is_some_and(|v| v.rule() == "catalog.active" && v.message() == "inactive supplier"))
    );
    let pin = editor.pin().unwrap();
    assert_eq!(pin.commit(), head);
    assert!(pin.view(vendor).unwrap().active);
    assert_eq!(pin.view(item).unwrap().price, 3);
    let values = || {
        let pin = editor.pin().unwrap();
        lots.iter()
            .map(|&lot| pin.view(lot).unwrap().value)
            .collect::<Vec<_>>()
    };
    assert_eq!(values(), [6, 9]);
    assert_eq!(change(true).unwrap().1.derived().evaluated, 2);
    assert_eq!(values(), [14, 21]);
}
