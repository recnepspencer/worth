//! A shipment produces packages. Labels and manifests are authored.
use worth_query_ops::OpsReadExt;
mod admission;
mod branches;
mod departing;
mod movements;
mod protection;
mod reviews;
use super::super::fixture::{OWNER, VIEWER};
use super::*;
use crate::suite::fixture::PlanKey;
use worth_query_decl::{
    advanced_naming::WorthNameDiscriminator, advanced_naming::WorthNameRole,
    advanced_naming::WorthNamingScheme, ProducerRefusal, Rights,
};
use worth_query_host::{Grant, GrantTarget, NameSelection, ResolvedName};
use worth_query_open::advanced_naming::NamePlan;

#[derive(WorthEntity)]
#[worth(name = "shipping.account")]
pub struct Account {
    pub code: u64,
}

#[derive(WorthEntity)]
#[worth(name="shipping.order", disclosed_with=Account)]
pub struct Order {
    pub account: EntityRef<Account>,
    pub mode: u64,
    pub price: u64,
}

#[derive(WorthEntity)]
#[worth(name = "shipping.package", disclosed_with=Account, via=account, local_key=PlanKey)]
pub struct Package {
    pub part: u64,
    pub price: u64,

    pub account: worth_query_decl::EntityRef<Account>,
}

#[derive(WorthEntity)]
#[worth(name = "shipping.manifest")]
pub struct Manifest {
    pub revision: u64,
    #[worth(weak_ref = "manifest remembers a retired package")]
    pub item: Option<EntityRef<Package>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="shipping.next",from=Package,to=Package)]
pub struct Next;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="shipping.contains",from=Order,to=Package)]
pub struct Contains;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="shipping.destination",from=Package,to=Order)]
pub struct Destination;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="shipping.bill_to",from=Package,to=Account)]
pub struct BillTo;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="shipping.note",from=Manifest,to=Package,on_delete=detach)]
pub struct Note;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="shipping.reserved",from=Manifest,to=Package)]
pub struct Reserved;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "shipping.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(name="shipping.side",role=Role)]
pub struct Side {
    index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(name="shipping.names",entity=Package,role=Role,split(Side=Side))]
pub struct Names;

#[worth_query_decl::listing(name="shipping.packages",from=Package,public,order_by(part))]
pub struct Packages;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "shipping.unpacked")]
pub enum Unpacked {
    #[worth(say = "split requires a whole shipment")]
    PartialShipment,
}

#[derive(WorthProducer)]
#[worth(names(Names), name="shipping.pack", refusal = Unpacked, subject = Order, output=u64, departing(Package::PART, Package::PRICE), emits(Package,Next,Contains,Destination,BillTo), reads(Order::{ACCOUNT, MODE, PRICE}))]
pub struct Pack;

#[derive(WorthProducer)]
#[worth(name="shipping.contents", subject = Package, output=Vec<u8>, reads(Package::PART))]
pub struct Contents;

#[derive(WorthProducer)]
#[worth(name = "shipping.total", subject = Order, output = u64, reads(Order::MODE, Package::PRICE), outgoing(Contains))]
pub struct Total;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "shipping.op")]
#[repr(u8)]
pub enum ShipOp {
    SeedWorld {
        mode: u64,
    } = 1,
    SeedScopedOrder {
        scope: u64,
        code: u64,
        mode: u64,
        price: u64,
    } = 2,
    InsertOrder {
        account: EntityRef<Account>,
        mode: u64,
        price: u64,
    } = 3,
    SetOrderMode {
        order: EntityRef<Order>,
        mode: u64,
    } = 4,
    SetOrderPrice {
        order: EntityRef<Order>,
        price: u64,
    } = 5,
    SetManifestRevision {
        manifest: EntityRef<Manifest>,
        revision: u64,
    } = 6,
    SetManifestItem {
        manifest: EntityRef<Manifest>,
        item: Option<EntityRef<Package>>,
    } = 7,
    RelateNote {
        manifest: EntityRef<Manifest>,
        package: EntityRef<Package>,
    } = 8,
    RelateReserved {
        manifest: EntityRef<Manifest>,
        package: EntityRef<Package>,
    } = 9,
    DeleteOrder {
        order: EntityRef<Order>,
    } = 10,
    DeleteAccount {
        account: EntityRef<Account>,
    } = 11,
    DeleteManifest {
        manifest: EntityRef<Manifest>,
    } = 12,
    MoveAccountScope {
        account: EntityRef<Account>,
        scope: u64,
    } = 13,
    AssertPackagePrice {
        package: EntityRef<Package>,
        expected: u64,
    } = 14,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.ship_out",version=1,life=owner)]
pub struct ShipOut {
    pub accounts: worth_query_decl::BoundedVec<EntityRef<Account>, 4096>,
    pub orders: worth_query_decl::BoundedVec<EntityRef<Order>, 4096>,
    pub manifests: worth_query_decl::BoundedVec<EntityRef<Manifest>, 4096>,
}

#[derive(worth_query_decl::WorthAction)]
#[worth(
    name = "shipping.edit",
    writes(Account, Order, Manifest, Note, Reserved)
)]
pub struct Ship {
    pub ops: worth_query_decl::BoundedVec<ShipOp, 4096>,
}

impl Ship {
    pub fn one(op: ShipOp) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(vec![op]).unwrap(),
        }
    }
}

impl worth_query_host::InstalledAction<Shipping> for Ship {
    type Made = ShipOut;
    type Refusal = worth_query_host::Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, Shipping, Self>,
        input: Self,
        _resources: &<Shipping as worth_query_decl::lowering::ProgramScope>::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = ShipOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                ShipOp::SeedWorld { mode } => {
                    let owner = d.insert(Account { code: 1 })?;
                    let order = d.insert(Order {
                        account: owner,
                        mode,
                        price: 50,
                    })?;
                    let manifest = d.insert(Manifest {
                        revision: 0,
                        item: None,
                    })?;
                    out.accounts.try_push(owner)?;
                    out.orders.try_push(order)?;
                    out.manifests.try_push(manifest)?;
                }
                ShipOp::SeedScopedOrder {
                    scope,
                    code,
                    mode,
                    price,
                } => {
                    d.in_scope(worth_query_decl::ScopeKey::__from_raw_storage(scope));
                    let account = d.insert(Account { code })?;
                    let order = d.insert(Order {
                        account,
                        mode,
                        price,
                    })?;
                    out.accounts.try_push(account)?;
                    out.orders.try_push(order)?;
                }
                ShipOp::InsertOrder {
                    account,
                    mode,
                    price,
                } => {
                    out.orders.try_push(d.insert(Order {
                        account,
                        mode,
                        price,
                    })?)?;
                }
                ShipOp::SetOrderMode { order, mode } => d.set(order, Order::MODE, mode)?,
                ShipOp::SetOrderPrice { order, price } => d.set(order, Order::PRICE, price)?,
                ShipOp::SetManifestRevision { manifest, revision } => {
                    d.set(manifest, Manifest::REVISION, revision)?
                }
                ShipOp::SetManifestItem { manifest, item } => {
                    d.set(manifest, Manifest::ITEM, item)?
                }
                ShipOp::RelateNote { manifest, package } => d.relate::<Note>(manifest, package)?,
                ShipOp::RelateReserved { manifest, package } => {
                    d.relate::<Reserved>(manifest, package)?
                }
                ShipOp::DeleteOrder { order } => d.delete(order)?,
                ShipOp::DeleteAccount { account } => d.delete(account)?,
                ShipOp::DeleteManifest { manifest } => d.delete(manifest)?,
                ShipOp::MoveAccountScope { account, scope } => d.move_scope(
                    account,
                    worth_query_decl::ScopeKey::__from_raw_storage(scope),
                )?,
                ShipOp::AssertPackagePrice { package, expected } => {
                    assert_eq!(d.get_row(package)?.unwrap().price, expected);
                }
            }
        }
        Ok(out)
    }
}

#[worth_query_host::action(name = "shipping.core.set_order_price", writes(Order::PRICE))]
pub fn set_order_price(
    d: &mut worth_query_host::Draft<'_, Shipping, SetOrderPrice>,
    row: worth_query_decl::EntityRef<Order>,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Order::PRICE, value)
}

#[worth_query_host::action(name = "shipping.core.unrelate_reserved", writes(Reserved))]
pub fn unrelate_reserved(
    d: &mut worth_query_host::Draft<'_, Shipping, UnrelateReserved>,
    from: worth_query_decl::EntityRef<Manifest>,
    to: worth_query_decl::EntityRef<Package>,
) -> Result<(), worth_query_host::Error> {
    d.unrelate::<Reserved>(from, to)
}

worth_program! {
    pub struct Shipping;
    name:"shipping.core",




    declare: [protection::Review, protection::Release, Account,Order,Package,Manifest, Pack,Contents,Total, Ship, Names, Packages, Next,Contains,Note,Reserved,Destination,BillTo, SetOrderPrice, UnrelateReserved],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name = "shipping.order_birth", version = 1)]
struct OrderBirth {
    order: EntityRef<Order>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name = "shipping.pattern", version = 1)]
struct Pattern {
    source: OrderBirth,
    slot: u64,
}
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name = "shipping.mirror", version = 1)]
struct Mirror {
    source: Pattern,
    slot: u64,
}
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name = "shipping.blend", version = 1)]
struct Blend {
    source: Mirror,
    slot: u64,
}
fn shipping(disk: &RamDisk) -> Home<Shipping> {
    worth_query_open::HomeBuilder::<Shipping>::new(RamMedia::new(disk), config())
        .bind_row_producer::<Pack>(|r, id, rows| {
            let mode = r.read_field(id, Order::MODE)?;
            let price = r.read_field(id, Order::PRICE)?;
            let row = |part| NewPackage { part, price };
            if (mode == 1 && price != 52) || mode == 7 || price == 51 {
                let slot = rows.put(PlanKey::word("whole"), row(0))?;
                rows.link::<Contains>(id.into(), slot.clone().into())?;
                rows.link::<Destination>(slot.clone().into(), id.into())?;
                let plan = if mode == 7 || price == 55 {
                    NamePlan::retire()
                } else if price == 56 {
                    NamePlan::birth::<Names>(&PlanKey::word("shared"))
                } else {
                    NamePlan::birth::<Names>(&Blend {
                        source: Mirror {
                            source: Pattern {
                                source: OrderBirth { order: id },
                                slot: 3,
                            },
                            slot: 2,
                        },
                        slot: 1,
                    })
                };
                rows.name(slot, plan)?;
            } else if mode == 2 || mode == 4 {
                let a = rows.put(PlanKey::word("a"), row(1))?;
                let b = rows.put(PlanKey::word("b"), row(2))?;
                rows.link::<Next>(a.clone().into(), b.clone().into())?;
                rows.link::<Contains>(id.into(), a.clone().into())?;
                rows.name(
                    a,
                    NamePlan::split::<Names, _>(
                        PlanKey::word("whole"),
                        Role::Side,
                        Side { index: 1 },
                    ),
                )?;
                rows.name(
                    b,
                    NamePlan::split::<Names, _>(
                        PlanKey::word("whole"),
                        Role::Side,
                        Side {
                            index: if mode == 4 || price == 54 { 1 } else { 2 },
                        },
                    ),
                )?;
            } else if mode == 8 {
                for (key, parent, index) in [
                    (PlanKey::word("b"), PlanKey::word("whole"), 2),
                    (PlanKey::word("c"), PlanKey::word("a"), 3),
                    (PlanKey::word("d"), PlanKey::word("a"), 4),
                ] {
                    let slot = rows.put(key, row(index))?;
                    rows.name(
                        slot,
                        NamePlan::split::<Names, _>(parent, Role::Side, Side { index }),
                    )?;
                }
            } else if mode == 3 {
                let slot = rows.put(PlanKey::word("merged"), row(3))?;
                rows.name(
                    slot,
                    NamePlan::merge(&[PlanKey::word("a"), PlanKey::word("b")]),
                )?;
            } else if mode == 5 {
                for key in [PlanKey::word("a"), PlanKey::word("b")] {
                    let slot = rows.put(key, row(4))?;
                    rows.name(slot, NamePlan::birth::<Names>(&PlanKey::word("collision")))?;
                }
            } else if mode == 6 {
                let account = r.read_field(id, Order::ACCOUNT)?;
                let slot = rows.put(PlanKey::word("x"), row(1))?;
                // The reference field is declared, reading the account is not.
                let _ = rows.link::<BillTo>(slot.into(), account.into());
            }
            Ok(mode)
        })
        .bind_producer::<Contents>(|r, id| {
            let part = r.read_field(id, Package::PART)?;
            Ok(vec![u8::from(part > 0); 100_000])
        })
        .bind_producer::<Total>(|r, id| {
            let mut total = 0;
            for item in r.outgoing::<Contains>(id)? {
                total += r.read_field(item, Package::PRICE)?;
            }
            Ok(total)
        })
        .open()
        .unwrap()
        .0
}

mod world;
use world::*;

#[test]
fn splits_and_merges_preserve_typed_lineage_and_pinned_links_after_reopen() {
    let disk = RamDisk::new();
    let (who, parent, merged, order) = {
        let w = setup(&disk);
        let whole = packages(&w.s)[0];
        let old = w.s.pin().unwrap();
        assert_eq!(old.output::<Total>(w.order).unwrap(), Some(50));
        let parent = old.name_of(whole.id()).unwrap().unwrap();
        w.s.act(SetOrderPrice {
            row: w.order,
            value: 70,
        })
        .unwrap();
        assert_eq!(
            w.s.pin().unwrap().name_of(whole.id()).unwrap(),
            Some(parent)
        );
        w.mode(2).unwrap();
        let parts = packages(&w.s);
        let split = w.s.pin().unwrap();
        assert_eq!(split.output::<Total>(w.order).unwrap(), Some(70));
        assert!(split.edge::<Next>(parts[0], parts[1]).unwrap());
        assert!(split.edge::<Contains>(w.order, parts[0]).unwrap());
        assert!(!split.exists(whole).unwrap());
        assert!(old.edge::<Contains>(w.order, whole).unwrap());
        assert_eq!(old.row(whole).unwrap().price, 50);
        for (index, id) in [1, 2].into_iter().zip(&parts) {
            assert_eq!(
                split
                    .resolve_side::<Names, _>(parent, Role::Side, &Side { index })
                    .unwrap(),
                ResolvedName::Exact(id.id())
            );
        }
        w.mode(3).unwrap();
        assert!(split.edge::<Next>(parts[0], parts[1]).unwrap());
        let merged = packages(&w.s)[0];
        let now = w.s.pin().unwrap();
        assert_eq!(now.lineage_of(merged).unwrap().unwrap().parents.len(), 2);
        assert_eq!(
            now.resolve_name(parent, NameSelection::Exact).unwrap(),
            ResolvedName::Exact(merged.id())
        );
        worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
        (w.s.principal(), parent, merged, w.order)
    };
    disk.crash();
    let home = shipping(&disk);
    let s = home.session(who).unwrap();
    assert_eq!(
        s.pin()
            .unwrap()
            .resolve_name(parent, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Exact(merged.id())
    );
    let name = s.pin().unwrap().name_of(merged.id()).unwrap().unwrap();
    s.act(Ship::one(ShipOp::DeleteOrder { order })).unwrap();
    assert!(matches!(
        s.pin()
            .unwrap()
            .resolve_name(name, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Retired { .. }
    ));
}

#[test]
fn failed_batches_and_strong_links_roll_back_while_weak_links_detach() {
    let w = setup(&RamDisk::new());
    let id = packages(&w.s)[0];
    let s = &w.s;
    let before = s.pin().unwrap();
    for bad in [4, 5, 6] {
        assert!(w.mode(bad).is_err());
        assert_eq!(s.pin().unwrap().commit(), before.commit());
        assert_eq!(packages(s), [id]);
        assert_eq!(
            s.pin().unwrap().name_of(id.id()).unwrap(),
            before.name_of(id.id()).unwrap()
        );
    }
    s.act(Ship {
        ops: worth_query_decl::BoundedVec::new(vec![
            ShipOp::AssertPackagePrice {
                package: id,
                expected: 50,
            },
            ShipOp::RelateNote {
                manifest: w.manifest,
                package: id,
            },
            ShipOp::RelateReserved {
                manifest: w.manifest,
                package: id,
            },
        ])
        .unwrap(),
    })
    .unwrap();
    let linked = s.pin().unwrap();
    assert!(w.mode(0).is_err());
    assert_eq!(s.pin().unwrap().commit(), linked.commit());
    s.act(UnrelateReserved {
        from: w.manifest,
        to: id,
    })
    .unwrap();
    w.mode(0).unwrap();
    assert!(packages(s).is_empty());
    assert!(linked.edge::<Note>(w.manifest, id).unwrap());
    assert!(!s.pin().unwrap().edge::<Note>(w.manifest, id).unwrap());
    w.mode(1).unwrap();
    assert_eq!(packages(s), [id]);
    assert!(!s.pin().unwrap().edge::<Note>(w.manifest, id).unwrap());
}

mod suppression;
