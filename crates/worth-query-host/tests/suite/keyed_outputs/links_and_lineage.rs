//! A shipment produces packages. Labels and manifests are authored.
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
    ProducerRefusal, Rights, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme,
};
use worth_query_host::{Grant, GrantTarget, NamePlan, NameSelection, ResolvedName, SnapshotRead};

#[derive(WorthSchema)]
#[worth(entity = "shipping.account")]
pub struct Account {
    pub code: u64,
}

#[derive(WorthSchema)]
#[worth(entity="shipping.order", disclosed_with=Account)]
pub struct Order {
    pub account: EntityRef<Account>,
    pub mode: u64,
    pub price: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "shipping.package", disclosed_with=Account, via=account, local_key=PlanKey)]
pub struct Package {
    pub part: u64,
    pub price: u64,

    pub account: worth_query_decl::EntityRef<Account>,
}

#[derive(WorthSchema)]
#[worth(entity = "shipping.manifest")]
pub struct Manifest {
    pub revision: u64,
    #[worth(weak_ref = "manifest remembers a retired package")]
    pub item: Option<EntityRef<Package>>,
}

#[derive(WorthSchema)]
#[worth(relation="shipping.next",from=Package,to=Package)]
pub struct Next;

#[derive(WorthSchema)]
#[worth(relation="shipping.contains",from=Order,to=Package)]
pub struct Contains;

#[derive(WorthSchema)]
#[worth(relation="shipping.destination",from=Package,to=Order)]
pub struct Destination;

#[derive(WorthSchema)]
#[worth(relation="shipping.bill_to",from=Package,to=Account)]
pub struct BillTo;

#[derive(WorthSchema)]
#[worth(relation="shipping.note",from=Manifest,to=Package,on_delete=detach)]
pub struct Note;

#[derive(WorthSchema)]
#[worth(relation="shipping.reserved",from=Manifest,to=Package)]
pub struct Reserved;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "shipping.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace="shipping.side",role=Role)]
pub struct Side {
    index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(scheme="shipping.names",entity=Package,role=Role,split(Side=Side))]
pub struct Names;

#[derive(WorthQuery)]
#[worth(query="shipping.packages",from=Package,public,order_by(part))]
pub struct Packages;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "shipping.unpacked")]
pub enum Unpacked {
    #[worth(say = "split requires a whole shipment")]
    PartialShipment,
}

#[derive(WorthProducer)]
#[worth(names(Names), producer="shipping.pack", refusal = Unpacked, subject = Order, output=u64, departing(Package::PART, Package::PRICE), emits(Package,Next,Contains,Destination,BillTo), reads(Order::{ACCOUNT, MODE, PRICE}))]
pub struct Pack;

#[derive(WorthProducer)]
#[worth(producer="shipping.contents", subject = Package, output=Vec<u8>, reads(Package::PART))]
pub struct Contents;

#[derive(WorthProducer)]
#[worth(producer = "shipping.total", subject = Order, output = u64, reads(Order::MODE, Package::PRICE), outgoing(Contains))]
pub struct Total;

#[derive(WorthAction)]
#[worth(
    action = "shipping.edit",
    writes(Account, Order, Manifest, Note, Reserved)
)]
pub struct Ship {}

worth_program! {
    pub struct Shipping;
    name:"shipping.core",
    entities:[Account,Order,Package,Manifest],
    relations:[Next,Contains,Note,Reserved,Destination,BillTo],
    actions:[Ship], producers:[Pack,Contents,Total], queries:[Packages], naming:[Names],
    branches:[protection::Release], policies:[protection::Review],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(key = "shipping.order_birth", version = 1)]
struct OrderBirth {
    order: EntityRef<Order>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(key = "shipping.pattern", version = 1)]
struct Pattern {
    source: OrderBirth,
    slot: u64,
}
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(key = "shipping.mirror", version = 1)]
struct Mirror {
    source: Pattern,
    slot: u64,
}
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(key = "shipping.blend", version = 1)]
struct Blend {
    source: Mirror,
    slot: u64,
}
fn shipping(disk: &RamDisk) -> Home<Shipping> {
    Home::<Shipping>::builder(RamMedia::new(disk), config())
        .produce_rows::<Pack>(|r, id, rows| {
            let mode = r.field(id, Order::MODE)?;
            let price = r.field(id, Order::PRICE)?;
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
                let account = r.field(id, Order::ACCOUNT)?;
                let slot = rows.put(PlanKey::word("x"), row(1))?;
                // The reference field is declared, reading the account is not.
                let _ = rows.link::<BillTo>(slot.into(), account.into());
            }
            Ok(mode)
        })
        .produce::<Contents>(|r, id| {
            let part = r.field(id, Package::PART)?;
            Ok(vec![u8::from(part > 0); 100_000])
        })
        .produce::<Total>(|r, id| {
            let mut total = 0;
            for item in r.outgoing::<Contains>(id)? {
                total += r.field(item, Package::PRICE)?;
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
        assert_eq!(old.produced::<Total>(w.order).unwrap(), Some(50));
        let parent = old.name_of(whole.id()).unwrap().unwrap();
        w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
            d.set(w.order, Order::PRICE, 70)
        })
        .and_then(Acted::executed)
        .unwrap();
        assert_eq!(
            w.s.pin().unwrap().name_of(whole.id()).unwrap(),
            Some(parent)
        );
        w.mode(2).unwrap();
        let parts = packages(&w.s);
        let split = w.s.pin().unwrap();
        assert_eq!(split.produced::<Total>(w.order).unwrap(), Some(70));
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
        w.home.checkpoint().unwrap();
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
    s.act::<Ship, _>(Run::Fresh, who, None, |d| d.delete(order))
        .and_then(Acted::executed)
        .unwrap();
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
    s.act::<Ship, _>(Run::Fresh, s.principal(), None, |d| {
        assert_eq!(d.row(id)?.price, 50);
        d.relate::<Note>(w.manifest, id)?;
        d.relate::<Reserved>(w.manifest, id)
    })
    .and_then(Acted::executed)
    .unwrap();
    let linked = s.pin().unwrap();
    assert!(w.mode(0).is_err());
    assert_eq!(s.pin().unwrap().commit(), linked.commit());
    s.act::<Ship, _>(Run::Fresh, s.principal(), None, |d| {
        d.unrelate::<Reserved>(w.manifest, id)
    })
    .and_then(Acted::executed)
    .unwrap();
    w.mode(0).unwrap();
    assert!(packages(s).is_empty());
    assert!(linked.edge::<Note>(w.manifest, id).unwrap());
    assert!(!s.pin().unwrap().edge::<Note>(w.manifest, id).unwrap());
    w.mode(1).unwrap();
    assert_eq!(packages(s), [id]);
    assert!(!s.pin().unwrap().edge::<Note>(w.manifest, id).unwrap());
}

#[test]
fn denying_the_account_hides_existence_links_counts_names_blobs_and_deltas() {
    let w = setup(&RamDisk::new());
    let who = principal(&w.home, "viewer", VIEWER);
    let viewer = w.home.session(who).unwrap();
    let id = packages(&viewer)[0];
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
        d.relate::<Note>(w.manifest, id)
    })
    .and_then(Acted::executed)
    .unwrap();
    let shown = viewer.pin().unwrap();
    assert!(shown.edge::<Note>(w.manifest, id).unwrap());
    let name = shown.name_of(id.id()).unwrap().unwrap();
    assert_eq!(
        shown.produced::<Contents>(id).unwrap().unwrap().len(),
        100_000
    );
    w.home
        .govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(b"deny"),
                who,
                Rights::of(VIEWER),
                GrantTarget::Entity(w.owner.id()),
            ))
        })
        .unwrap();
    let hidden = viewer.pin().unwrap();
    assert!(!hidden.exists(w.order).unwrap());
    assert!(!hidden.exists(id).unwrap());
    assert!(hidden.exists(w.manifest).unwrap());
    assert!(!hidden.edge::<Note>(w.manifest, id).unwrap());
    assert_eq!(
        hidden
            .neighbors::<Note>(w.manifest, 5)
            .unwrap()
            .rows()
            .count(),
        0
    );
    assert!(hidden.get(id).unwrap().is_none());
    assert!(packages(&viewer).is_empty());
    assert!(!hidden.edge::<Contains>(w.order, id).unwrap());
    assert!(hidden.name_of(id.id()).unwrap().is_none());
    assert!(hidden.resolve_name(name, NameSelection::Exact).is_err());
    assert!(
        matches!(hidden.produced::<Contents>(id),Err(Error::NotFound(missing)) if missing==id.id())
    );
    w.mode(2).unwrap();
    let now = viewer.pin().unwrap();
    assert!(now.diff_from(&hidden).unwrap().is_empty());
    assert!(now.resolve_name(name, NameSelection::Exact).is_err());
    assert!(packages(&viewer).is_empty());
}

#[test]
fn recursive_origin_survives_suppression_but_a_replaced_order_has_a_new_life() {
    let w = setup(&RamDisk::new());
    let first = packages(&w.s)[0];
    let name = w.s.pin().unwrap().name_of(first.id()).unwrap().unwrap();
    w.mode(0).unwrap();
    assert!(packages(&w.s).is_empty());
    w.mode(1).unwrap();
    assert_eq!(packages(&w.s), [first]);
    assert_eq!(w.s.pin().unwrap().name_of(first.id()).unwrap(), Some(name));
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
        d.delete(w.order)?;
        d.insert(Order {
            account: w.owner,
            mode: 1,
            price: 50,
        })
    })
    .and_then(Acted::executed)
    .unwrap();
    let next = packages(&w.s)[0];
    assert_ne!(next, first);
    assert_ne!(w.s.pin().unwrap().name_of(next.id()).unwrap(), Some(name));
}
