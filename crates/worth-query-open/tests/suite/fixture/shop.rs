//! A shop floor program whose work orders link to a parts catalog they
//! may not write (`target_ability`), and whose purchase orders are
//! approved only by holders of a domain ability (`requires`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey,
    WorthAbilities, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Acted, Draft, Error, GrantTarget, Home, Run, Session, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::OpsDraftExt;

use super::{clock, grant, text, Interlude, HOME};

#[derive(Clone, Default)]
pub struct ShopHooks {
    pub approve_attempts: Arc<AtomicUsize>,
    pub approve_pause: Interlude,
    pub clock: Option<Arc<ManualClock>>,
}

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

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "shop.plan_op")]
#[repr(u8)]
pub enum PlanOp {
    InsertWorkOrder {
        title: BoundedString<32>,
    } = 1,
    RelateUses {
        order: EntityRef<WorkOrder>,
        part: EntityRef<CatalogPart>,
    } = 2,
    UnrelateUses {
        order: EntityRef<WorkOrder>,
        part: EntityRef<CatalogPart>,
    } = 3,
    RelateCites {
        order: EntityRef<WorkOrder>,
        part: EntityRef<CatalogPart>,
    } = 4,
    UnrelateCites {
        order: EntityRef<WorkOrder>,
        part: EntityRef<CatalogPart>,
    } = 5,
    DeleteWorkOrder {
        order: EntityRef<WorkOrder>,
    } = 6,
    SetWorkOrderTitle {
        order: EntityRef<WorkOrder>,
        title: BoundedString<32>,
    } = 7,
}

#[worth_query_host::action(name = "shop.plan", writes(WorkOrder, Uses, Cites))]
pub fn plan(
    d: &mut Draft<'_, Shop, Plan>,
    op: PlanOp,
) -> Result<Option<EntityRef<WorkOrder>>, Error> {
    match op {
        PlanOp::InsertWorkOrder { title } => Ok(Some(d.insert(WorkOrder { title })?)),
        PlanOp::RelateUses { order, part } => {
            d.relate::<Uses>(order, part)?;
            Ok(None)
        }
        PlanOp::UnrelateUses { order, part } => {
            d.unrelate::<Uses>(order, part)?;
            Ok(None)
        }
        PlanOp::RelateCites { order, part } => {
            d.relate::<Cites>(order, part)?;
            Ok(None)
        }
        PlanOp::UnrelateCites { order, part } => {
            d.unrelate::<Cites>(order, part)?;
            Ok(None)
        }
        PlanOp::DeleteWorkOrder { order } => {
            d.delete(order)?;
            Ok(None)
        }
        PlanOp::SetWorkOrderTitle { order, title } => {
            d.set(order, WorkOrder::TITLE, title)?;
            Ok(None)
        }
    }
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "shop.curate_op")]
#[repr(u8)]
pub enum CurateOp {
    InsertCatalogPart {
        name: BoundedString<32>,
        cost: i64,
    } = 1,
    SetCatalogPartCost {
        part: EntityRef<CatalogPart>,
        cost: i64,
    } = 2,
    DeleteCatalogPart {
        part: EntityRef<CatalogPart>,
    } = 3,
    InsertPurchaseOrder {
        approved: bool,
    } = 4,
    SetPurchaseOrderApproved {
        po: EntityRef<PurchaseOrder>,
        approved: bool,
    } = 5,
    DeletePurchaseOrder {
        po: EntityRef<PurchaseOrder>,
    } = 6,
    InsertPurchaseOrderInCatalog {
        approved: bool,
    } = 7,
    InsertAndDeletePurchaseOrder = 8,
    ScheduleCurate = 9,
    ScheduleApprove = 10,
    UnrelateAndDeletePart {
        order: EntityRef<WorkOrder>,
        part: EntityRef<CatalogPart>,
        uses: bool,
    } = 11,
}

#[derive(Clone, Debug, Default)]
pub struct CurateResult {
    pub part: Option<EntityRef<CatalogPart>>,
    pub po: Option<EntityRef<PurchaseOrder>>,
}

#[worth_query_host::action(name = "shop.curate", writes(CatalogPart, PurchaseOrder, Uses, Cites))]
pub fn curate(d: &mut Draft<'_, Shop, Curate>, op: CurateOp) -> Result<CurateResult, Error> {
    let mut out = CurateResult::default();
    match op {
        CurateOp::InsertCatalogPart { name, cost } => {
            out.part = Some(d.in_scope(CATALOG).insert(CatalogPart { name, cost })?);
        }
        CurateOp::SetCatalogPartCost { part, cost } => d.set(part, CatalogPart::COST, cost)?,
        CurateOp::DeleteCatalogPart { part } => d.delete(part)?,
        CurateOp::InsertPurchaseOrder { approved } => {
            out.po = Some(d.insert(PurchaseOrder { approved })?);
        }
        CurateOp::SetPurchaseOrderApproved { po, approved } => {
            d.set(po, PurchaseOrder::APPROVED, approved)?;
        }
        CurateOp::DeletePurchaseOrder { po } => d.delete(po)?,
        CurateOp::InsertPurchaseOrderInCatalog { approved } => {
            out.po = Some(d.in_scope(CATALOG).insert(PurchaseOrder { approved })?);
        }
        CurateOp::InsertAndDeletePurchaseOrder => {
            let po = d.insert(PurchaseOrder { approved: false })?;
            d.delete(po)?;
            out.po = Some(po);
        }
        CurateOp::ScheduleCurate => {
            let temporal = worth_query_ops::Temporal::Interval {
                period: worth_query_host::TickSpan::new(1_000_000).unwrap(),
                missed: worth_query_ops::MissedTicks::CatchUpAll,
            };
            d.schedule::<ScheduledCurate>(b"curate", temporal)?;
        }
        CurateOp::ScheduleApprove => {
            let temporal = worth_query_ops::Temporal::Interval {
                period: worth_query_host::TickSpan::new(1_000_000).unwrap(),
                missed: worth_query_ops::MissedTicks::CatchUpAll,
            };
            d.schedule::<ScheduledApprovePo>(b"approve", temporal)?;
        }
        CurateOp::UnrelateAndDeletePart { order, part, uses } => {
            if uses {
                d.unrelate::<Uses>(order, part)?;
            } else {
                d.unrelate::<Cites>(order, part)?;
            }
            d.delete(part)?;
        }
    }
    Ok(out)
}

#[worth_query_host::action(name = "shop.scheduled_curate", writes(PurchaseOrder), schedule)]
pub fn scheduled_curate(
    _d: &mut Draft<'_, Shop, ScheduledCurate>,
    _occ: &worth_query_host::Occurrence,
) -> Result<(), Error> {
    Ok(())
}

#[worth_query_host::action(
    name = "shop.scheduled_approve_po",
    writes(PurchaseOrder),
    requires = ShopAbility::ApprovePo,
    schedule
)]
pub fn scheduled_approve_po(
    _d: &mut Draft<'_, Shop, ScheduledApprovePo>,
    _occ: &worth_query_host::Occurrence,
) -> Result<(), Error> {
    Ok(())
}

#[worth_query_host::action(
    name = "shop.approve_po",
    subject = po,
    writes(PurchaseOrder),
    requires = ShopAbility::ApprovePo,
    with = ShopHooks
)]
pub fn approve_po(
    d: &mut Draft<'_, Shop, ApprovePo>,
    hooks: &ShopHooks,
    po: EntityRef<PurchaseOrder>,
    pause_on_first: bool,
    advance_secs: u64,
) -> Result<(), Error> {
    let attempt = hooks.approve_attempts.fetch_add(1, Ordering::SeqCst) + 1;
    if pause_on_first && attempt == 1 {
        hooks.approve_pause.pause();
    }
    if advance_secs > 0
        && let Some(clock) = &hooks.clock
    {
        clock.advance(Duration::from_secs(advance_secs)).unwrap();
    }
    d.set(po, PurchaseOrder::APPROVED, true)
}

#[worth_query_host::action(
    name = "shop.review_po",
    subject = po,
    basis = reviewed,
    writes(PurchaseOrder),
    requires = ShopAbility::ApprovePo
)]
pub fn review_po(
    d: &mut Draft<'_, Shop, ReviewPo>,
    po: EntityRef<PurchaseOrder>,
) -> Result<(), Error> {
    d.set(po, PurchaseOrder::APPROVED, true)
}

worth_program! {
    pub struct Shop;
    name: "shop.floor",
    resources: [ShopHooks],
    declare: [WorkOrder, CatalogPart, PurchaseOrder, ShopAbility, Plan, Curate, ApprovePo, ReviewPo, ScheduledCurate, ScheduledApprovePo, Uses, Cites],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The planners' partition: work orders and purchase orders.
pub const FLOOR: ScopeKey = ScopeKey::DEFAULT;
/// The curators' partition: the parts catalog.
pub const CATALOG: ScopeKey = ScopeKey::__from_raw_storage(1);
pub const LINK: Ability = ShopAbility::Link.ability();
pub const APPROVE_PO: Ability = ShopAbility::ApprovePo.ability();

pub fn home() -> Home<Shop> {
    home_with(ShopHooks::default())
}

pub fn home_with(hooks: ShopHooks) -> Home<Shop> {
    let clk = hooks.clock.clone().unwrap_or_else(clock);
    let config = HomeConfig::new(HOME, clk, CursorKey::new([7; 32]));
    worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config)
        .provide(hooks)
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
    let (res, _) = curator
        .act(Run::fresh(Curate {
            op: CurateOp::InsertCatalogPart {
                name: text("m6 bolt"),
                cost: 12,
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    (curator, res.part.unwrap())
}

/// A planner holding `catalog` on the catalog, and one work order of its.
pub fn planning(home: &Home<Shop>, catalog: &[Ability]) -> (Session<Shop>, EntityRef<WorkOrder>) {
    let planner = member(home, "planner", (WRITE, catalog));
    let (order, _) = planner
        .act(Run::fresh(Plan {
            op: PlanOp::InsertWorkOrder {
                title: text("rebuild press"),
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    (planner, order.unwrap())
}

/// Relates `order` to `part` through `Uses` as one plan.
pub fn relate_uses(
    planner: &Session<Shop>,
    order: EntityRef<WorkOrder>,
    part: EntityRef<CatalogPart>,
) -> Result<(), Error> {
    planner
        .act(Run::fresh(Plan {
            op: PlanOp::RelateUses { order, part },
        }))
        .and_then(Acted::executed)
        .map(drop)
}

/// Relates `order` to `part` through `Cites` as one plan.
pub fn relate_cites(
    planner: &Session<Shop>,
    order: EntityRef<WorkOrder>,
    part: EntityRef<CatalogPart>,
) -> Result<(), Error> {
    planner
        .act(Run::fresh(Plan {
            op: PlanOp::RelateCites { order, part },
        }))
        .and_then(Acted::executed)
        .map(drop)
}

/// An approver holding `APPROVE_PO` on the floor under its own grant, and
/// one open purchase order.
pub fn approving(home: &Home<Shop>) -> (Session<Shop>, EntityRef<PurchaseOrder>) {
    let approver = member(home, "approver", (WRITE, &[]));
    let label = ("approver@po", approver.principal());
    grant(home, label, &[APPROVE_PO], GrantTarget::Scope(FLOOR));
    let (res, _) = approver
        .act(Run::fresh(Curate {
            op: CurateOp::InsertPurchaseOrder { approved: false },
        }))
        .and_then(Acted::executed)
        .unwrap();
    (approver, res.po.unwrap())
}

pub fn revoke_approval(home: &Home<Shop>) {
    let id = worth_query_host::grant_named(b"approver@po");
    home.govern(|tx| tx.revoke(GrantTarget::Scope(FLOOR), id))
        .unwrap();
}
