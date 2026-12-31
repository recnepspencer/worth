//! A shop floor program whose work orders link to a parts catalog they
//! may not write (`target_ability`), and whose purchase orders are
//! approved only by holders of a domain ability (`requires`).

use worth_query_decl::{
    lowering::UnboundRelation, worth_program, Ability, BoundedString, BranchAuthorization,
    Declares, EntityRef, RebacPolicy, Relation, ScopeKey, WorthAbilities, WorthAction, WorthEntity,
    Writes,
};
use worth_query_host::{Acted, Error, GrantTarget, Home, Run, Session, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

use super::{clock, grant, text, HOME};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "shop.abilities")]
pub enum ShopAbility {
    Link,
    ApprovePo,
}

#[derive(WorthEntity)]
#[worth(name = "shop.work_order")]
pub struct WorkOrder {
    pub title: BoundedString<32>,
}

#[derive(WorthEntity)]
#[worth(name = "shop.catalog_part")]
pub struct CatalogPart {
    pub name: BoundedString<32>,
    #[worth(sensitive)]
    pub cost: i64,
}

/// A work order uses catalog parts, across partitions: linking one needs
/// `Link` on the part, and deleting the part detaches it.
#[derive(worth_query_decl::WorthRelation)]
#[worth(
    name = "shop.uses",
    from = WorkOrder,
    to = CatalogPart,
    on_delete = detach,
    cross_context,
    target_ability = ShopAbility::Link
)]
pub struct Uses;

/// A work order cites catalog parts: linking needs `Link`, and a cited
/// part may not be deleted.
#[derive(worth_query_decl::WorthRelation)]
#[worth(
    name = "shop.cites",
    from = WorkOrder,
    to = CatalogPart,
    cross_context,
    target_ability = ShopAbility::Link
)]
pub struct Cites;

#[derive(WorthEntity)]
#[worth(name = "shop.purchase_order")]
pub struct PurchaseOrder {
    pub approved: bool,
}

#[derive(WorthAction)]
#[worth(name = "shop.plan", writes(WorkOrder, Uses, Cites))]
pub struct Plan {}

#[derive(WorthAction)]
#[worth(name = "shop.curate", writes(CatalogPart, PurchaseOrder, Uses, Cites))]
pub struct Curate {}

#[derive(WorthAction)]
#[worth(name = "shop.approve_po", writes(PurchaseOrder), requires = ShopAbility::ApprovePo)]
pub struct ApprovePo {}

#[derive(WorthAction)]
#[worth(name = "shop.review_po", basis = reviewed, writes(PurchaseOrder), requires = ShopAbility::ApprovePo)]
pub struct ReviewPo {}

worth_program! {
    pub struct Shop;
    name: "shop.floor",
    entities: [WorkOrder, CatalogPart, PurchaseOrder],
    relations: [Uses, Cites],
    actions: [Plan, Curate, ApprovePo, ReviewPo],
    abilities: [ShopAbility],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The planners' partition: work orders and purchase orders.
pub const FLOOR: ScopeKey = ScopeKey::DEFAULT;
/// The curators' partition: the parts catalog.
pub const CATALOG: ScopeKey = ScopeKey::__from_raw_storage(1);
pub const LINK: Ability = ShopAbility::Link.ability();
pub const APPROVE_PO: Ability = ShopAbility::ApprovePo.ability();

pub fn home() -> Home<Shop> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .expect("the shop home opens")
        .0
}

/// Registers `name` writing on `MAIN` and holding `floor` on the floor
/// partition and `catalog` on the catalog, and opens its session.
pub fn member(
    home: &Home<Shop>,
    name: &str,
    (floor, catalog): (&[Ability], &[Ability]),
) -> Session<Shop> {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    let main = &[Ability::Read, Ability::Write];
    grant(
        home,
        (&format!("{name}@main"), who),
        main,
        GrantTarget::Branch(MAIN),
    );
    for (scope, held) in [(FLOOR, floor), (CATALOG, catalog)] {
        let label = format!("{name}@{}", scope.get());
        grant(home, (&label, who), held, GrantTarget::Scope(scope));
    }
    home.session(who).unwrap()
}

pub const WRITE: &[Ability] = &[Ability::Read, Ability::Write];

/// A curator holding the catalog alone, and one part it catalogued.
pub fn catalogued(home: &Home<Shop>) -> (Session<Shop>, EntityRef<CatalogPart>) {
    let curator = member(home, "curator", (&[], WRITE));
    let part = || CatalogPart {
        name: text("m6 bolt"),
        cost: 12,
    };
    let (part, _) = curator
        .act(Run::fresh(curator.principal(), Curate {}), |w, _| {
            w.in_scope(CATALOG).insert(part())
        })
        .and_then(Acted::executed)
        .unwrap();
    (curator, part)
}

/// A planner holding `catalog` on the catalog, and one work order of its.
pub fn planning(home: &Home<Shop>, catalog: &[Ability]) -> (Session<Shop>, EntityRef<WorkOrder>) {
    let planner = member(home, "planner", (WRITE, catalog));
    let order = || WorkOrder {
        title: text("rebuild press"),
    };
    let (order, _) = planner
        .act(Run::fresh(planner.principal(), Plan {}), |w, _| {
            w.insert(order())
        })
        .and_then(Acted::executed)
        .unwrap();
    (planner, order)
}

/// Relates `order` to `part` through `R` as one plan.
pub fn relate<R>(
    planner: &Session<Shop>,
    order: EntityRef<WorkOrder>,
    part: EntityRef<CatalogPart>,
) -> Result<(), Error>
where
    R: UnboundRelation<From = WorkOrder, To = CatalogPart>,
    Shop: Declares<Relation, R>,
    Plan: Writes<R>,
{
    planner
        .act(Run::fresh(planner.principal(), Plan {}), |w, _| {
            w.relate::<R>(order, part)
        })
        .and_then(Acted::executed)
        .map(drop)
}

/// An approver holding `APPROVE_PO` on the floor under its own grant, and
/// one open purchase order.
pub fn approving(home: &Home<Shop>) -> (Session<Shop>, EntityRef<PurchaseOrder>) {
    let approver = member(home, "approver", (WRITE, &[]));
    let label = ("approver@po", approver.principal());
    grant(home, label, &[APPROVE_PO], GrantTarget::Scope(FLOOR));
    let (po, _) = approver
        .act(Run::fresh(approver.principal(), Curate {}), |w, _| {
            w.insert(PurchaseOrder { approved: false })
        })
        .and_then(Acted::executed)
        .unwrap();
    (approver, po)
}

pub fn revoke_approval(home: &Home<Shop>) {
    let id = worth_query_host::grant_named(b"approver@po");
    home.govern(|tx| tx.revoke(GrantTarget::Scope(FLOOR), id))
        .unwrap();
}
