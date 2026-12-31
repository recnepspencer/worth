//! A warehouse's reorder signal stays public to clerks. Cost never does.
use crate::suite::fixture::{budget, config, entrant, principal, OWNER, VIEWER};
use crate::suite::one_job::{runs, AskOnce};
use worth_query_decl::lowering::{encode_column, Reduced};
use worth_query_decl::ReductionLeaf;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ExactSum, RebacPolicy, WorthBinaryValue,
    WorthEntity, WorthGroup, WorthProducer, WorthReduction, WorthSummary,
};
use worth_query_host::{Error, Home, Run, Session, SnapshotRead, MAIN};
use worth_query_open::{ExecutionRequestPolicy, RamDisk, RamMedia};
use worth_query_ops::CancellationSource;

#[derive(WorthEntity)]
#[worth(name = "stock.warehouse")]
pub struct Warehouse {
    pub reorder: i64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, worth_query_decl::WorthAbilities)]
#[worth(name = "stock.permissions")]
pub enum StockRights {
    Audit,
}

#[derive(WorthEntity)]
#[worth(name="stock.movement",disclosed_with=Warehouse,via=warehouse)]
pub struct Movement {
    pub warehouse: EntityRef<Warehouse>,
    pub bin: i64,
    pub posted: u64,
    pub delta: i64,
    #[worth(valid_until)]
    pub until: Option<worth_query_decl::Timestamp>,
    #[worth(sensitive)]
    pub unit_cost_cents: i64,
    #[worth(capability = StockRights::Audit)]
    pub adjustment: i64,
}

// The quantity is public even when the reservation's expiry is private.
#[derive(WorthEntity)]
#[worth(name = "stock.reservation", disclosed_with = Warehouse, via = warehouse)]
pub struct Reservation {
    pub warehouse: EntityRef<Warehouse>,
    pub bin: i64,
    pub quantity: i64,
    #[worth(sensitive, valid_until)]
    pub until: worth_query_decl::Timestamp,
}

#[derive(WorthGroup)]
#[worth(name = "stock.reservations", groups(Reservation by (Reservation::BIN)))]
pub struct Reservations;

#[derive(WorthReduction)]
#[worth(name = "stock.reserved", group = Reservations, leaf(Reservation::QUANTITY), summary = ExactSum<i64>)]
pub struct Reserved;

#[derive(WorthGroup)]
#[worth(name="stock.by_bin",groups(Movement by (Movement::BIN)))]
pub struct ByBin;

#[derive(WorthBinaryValue)]
#[worth(name = "stock.units")]
pub struct Units(pub i64);

#[derive(WorthReduction)]
#[worth(name="stock.on_hand",group=ByBin,ordered_by=Movement::POSTED,leaf(Movement::DELTA),summary=ExactSum<Units>)]
pub struct OnHand;

#[derive(WorthReduction)]
#[worth(name="stock.value",group=ByBin,leaf(Movement::UNIT_COST_CENTS),summary=ExactSum<i64>)]
pub struct StockValue;

#[derive(WorthReduction)]
#[worth(name="stock.adjustments",group=ByBin,leaf(Movement::ADJUSTMENT),summary=ExactSum<i64>)]
pub struct Adjustments;

// A noncommutative summary exposes both levels of the ordering contract.
#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "stock.latest")]
pub struct Latest(Option<i64>);
impl WorthSummary for Latest {
    const MAX_WIRE_BYTES: usize = 9;
    fn empty() -> Self {
        Self(None)
    }
    fn combine(&self, later: &Self) -> Self {
        Self(later.0.or(self.0))
    }
    fn samples() -> Vec<Self> {
        vec![Self(None), Self(Some(i64::MIN)), Self(Some(i64::MAX))]
    }
}
impl ReductionLeaf<i64> for Latest {
    fn leaf(delta: i64) -> Self {
        Self(Some(delta))
    }
}
#[derive(WorthReduction)]
#[worth(name="stock.last",group=ByBin,ordered_by=Movement::POSTED,leaf(Movement::DELTA),summary=Latest)]
pub struct Last;

// Returns the price of the most recent receipt, ignoring withdrawals.
// The second input alone must protect the whole producer output.
impl ReductionLeaf<(i64, i64)> for Latest {
    fn leaf((delta, price): (i64, i64)) -> Self {
        Self((delta > 0).then_some(price))
    }
}
#[derive(WorthReduction)]
#[worth(name="stock.receipt_cost",group=ByBin,ordered_by=Movement::POSTED,
        leaf(Movement::DELTA,Movement::UNIT_COST_CENTS),summary=Latest)]
pub struct ReceiptCost;

#[derive(WorthProducer)]
#[worth(name="stock.below",subject=Warehouse,reads(Warehouse::REORDER),reductions(OnHand),output=bool)]
pub struct BelowReorder;

#[derive(WorthProducer)]
#[worth(name="stock.order",subject=Warehouse,uses(BelowReorder),output=bool)]
pub struct OrderNeeded;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="stock.badge",question=EntityRef<Warehouse>,uses(BelowReorder),output=bool)]
pub struct ReorderBadge;

#[derive(WorthEntity)]
#[worth(name = "stock.decision", answers = ReorderBadge)]
pub struct Decision {
    pub warehouse: EntityRef<Warehouse>,
    #[worth(evidence)]
    pub asked: worth_query_decl::EvidenceRef<ReorderBadge>,
    #[worth(answer)]
    pub reorder: Option<bool>,
}

#[derive(WorthProducer)]
#[worth(name="stock.expensive",subject=Warehouse,reductions(ReceiptCost),output=bool)]
pub struct Expensive;
type Cost = Reduced<ExactSum<i64>>;
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="stock.cost",question=EntityRef<Warehouse>,reads(Warehouse::REORDER),memo(Warehouse::REORDER),reductions(StockValue),output=Cost)]
pub struct CostReading;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "stock.post_op")]
#[repr(u8)]
pub enum PostOp {
    InsertWarehouse {
        reorder: i64,
    } = 1,
    InsertMovement {
        warehouse: EntityRef<Warehouse>,
        bin: i64,
        posted: u64,
        delta: i64,
        until: Option<worth_query_decl::Timestamp>,
        unit_cost_cents: i64,
        adjustment: i64,
    } = 2,
    InsertMovementsRange {
        warehouse: EntityRef<Warehouse>,
        count: u64,
        until: worth_query_decl::Timestamp,
    } = 3,
    SetMovementBin {
        movement: EntityRef<Movement>,
        bin: i64,
    } = 4,
    SetMovementPosted {
        movement: EntityRef<Movement>,
        posted: u64,
    } = 5,
    SetMovementUntil {
        movement: EntityRef<Movement>,
        until: Option<worth_query_decl::Timestamp>,
    } = 6,
    SetMovementCostAndAdj {
        movement: EntityRef<Movement>,
        unit_cost_cents: i64,
        adjustment: i64,
    } = 7,
    DeleteMovement {
        movement: EntityRef<Movement>,
    } = 8,
    InsertReservation {
        warehouse: EntityRef<Warehouse>,
        bin: i64,
        quantity: i64,
        until: worth_query_decl::Timestamp,
    } = 9,
    RequestDecision {
        warehouse: EntityRef<Warehouse>,
    } = 10,
    ReadStagedTotal {
        warehouse: EntityRef<Warehouse>,
        adjustment: bool,
    } = 11,
    MoveAndCheckReceipts {
        warehouse: EntityRef<Warehouse>,
        row: EntityRef<Movement>,
    } = 12,
}

#[derive(Debug, Default)]
pub struct PostOut {
    pub warehouses: Vec<EntityRef<Warehouse>>,
    pub movements: Vec<EntityRef<Movement>>,
    pub staged_total: Option<(u64, i128)>,
}

#[worth_query_host::action(
    name = "stock.post",
    writes(Warehouse, Movement, Decision, Reservation)
)]
pub fn post(
    d: &mut worth_query_host::Draft<'_, Inventory, Post>,
    ops: worth_query_decl::BoundedVec<PostOp, 4096>,
) -> Result<PostOut, Error> {
    use worth_query_ops::OpsDraftAdvancedExt;
    let mut out = PostOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            PostOp::InsertWarehouse { reorder } => {
                out.warehouses.push(d.insert(Warehouse { reorder })?);
            }
            PostOp::InsertMovement {
                warehouse,
                bin,
                posted,
                delta,
                until,
                unit_cost_cents,
                adjustment,
            } => {
                out.movements.push(d.insert(Movement {
                    warehouse,
                    bin,
                    posted,
                    delta,
                    until,
                    unit_cost_cents,
                    adjustment,
                })?);
            }
            PostOp::InsertMovementsRange {
                warehouse,
                count,
                until,
            } => {
                for posted in 0..count {
                    d.insert(Movement {
                        warehouse,
                        bin: 7,
                        posted,
                        delta: 1,
                        until: Some(until),
                        unit_cost_cents: 10,
                        adjustment: -3,
                    })?;
                }
            }
            PostOp::SetMovementBin { movement, bin } => d.set(movement, Movement::BIN, bin)?,
            PostOp::SetMovementPosted { movement, posted } => {
                d.set(movement, Movement::POSTED, posted)?;
            }
            PostOp::SetMovementUntil { movement, until } => {
                d.set(movement, Movement::UNTIL, until)?;
            }
            PostOp::SetMovementCostAndAdj {
                movement,
                unit_cost_cents,
                adjustment,
            } => {
                d.set(movement, Movement::UNIT_COST_CENTS, unit_cost_cents)?;
                d.set(movement, Movement::ADJUSTMENT, adjustment)?;
            }
            PostOp::DeleteMovement { movement } => d.delete(movement)?,
            PostOp::InsertReservation {
                warehouse,
                bin,
                quantity,
                until,
            } => {
                d.insert(Reservation {
                    warehouse,
                    bin,
                    quantity,
                    until,
                })?;
            }
            PostOp::RequestDecision { warehouse } => {
                d.request_answer::<Decision>(warehouse)?;
            }
            PostOp::ReadStagedTotal {
                warehouse,
                adjustment,
            } => {
                let at = worth_query_decl::lowering::GroupRef::<ByBin>::new(warehouse, (7,));
                let total = if adjustment {
                    d.staged_total::<Adjustments>(&at)?
                } else {
                    d.staged_total::<StockValue>(&at)?
                };
                out.staged_total = Some((total.count(), total.sum()));
            }
            PostOp::MoveAndCheckReceipts { warehouse, row } => {
                let from = worth_query_decl::lowering::GroupRef::<Receipts>::new(warehouse, (7, 9));
                let to = worth_query_decl::lowering::GroupRef::<Receipts>::new(warehouse, (7, 10));
                let total = d.staged_total::<ByReceipt>(&from)?;
                assert_eq!((total.count(), total.sum()), (1, 5));
                d.set(row, Movement::POSTED, 10)?;
                let total = d.staged_total::<ByReceipt>(&from)?;
                assert_eq!((total.count(), total.sum()), (0, 0));
                let total = d.staged_total::<ByReceipt>(&to)?;
                assert_eq!((total.count(), total.sum()), (2, 16));
            }
        }
    }
    Ok(out)
}

worth_query_decl::worth_part! {
    pub struct Totals;
    declare: [OnHand,StockValue,Last,ReceiptCost,Adjustments,Reserved,ByReceipt],
}
#[worth_query_host::action(name = "stock.request_decision", subject = warehouse, writes(Decision))]
pub fn request_decision(
    d: &mut worth_query_host::Draft<'_, Inventory, RequestDecision>,
    warehouse: EntityRef<Warehouse>,
) -> Result<(), Error> {
    d.request_answer::<Decision>(warehouse)?;
    Ok(())
}

worth_program! {
    pub struct Inventory;
    name:"stock.inventory",

    parts:[Totals],


    declare: [Warehouse,Movement,Decision,Reservation, StockRights, BelowReorder, OrderNeeded, Expensive, Post, RequestDecision, ReorderBadge, CostReading],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, workers: usize) -> Result<Home<Inventory>, Error> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    Ok(worth_query_open::HomeBuilder::<Inventory>::new(
        RamMedia::new(disk),
        config().workers(policy).memo_budget(
            worth_query_open::MemoBudget::default()
                .reading_units(64)
                .unwrap(),
        ),
    )
    .bind_producer::<BelowReorder>(|reads, owner| {
        let total = reads.read_reduction::<OnHand>(
            &worth_query_decl::lowering::GroupRef::<ByBin>::new(owner, (7,)),
        )?;
        Ok(total.total().unwrap().1 < i128::from(reads.read_field(owner, Warehouse::REORDER)?))
    })
    .bind_producer::<OrderNeeded>(|reads, owner| Ok(reads.output::<BelowReorder>(owner)?.unwrap()))
    .bind_producer::<Expensive>(|reads, owner| {
        let latest = reads.read_reduction::<ReceiptCost>(
            &worth_query_decl::lowering::GroupRef::<ByBin>::new(owner, (7,)),
        )?;
        Ok(latest.0.is_some_and(|price| price > 40))
    })
    .bind_recipe::<ReorderBadge>(|c, owner| Ok(c.output::<BelowReorder>(*owner)?.unwrap()))
    .bind_recipe::<CostReading>(|c, owner| {
        Ok(
            c.reduction::<StockValue>(&worth_query_decl::lowering::GroupRef::<ByBin>::new(
                *owner,
                (7,),
            ))?,
        )
    })
    .open()?
    .0)
}

fn setup(home: &Home<Inventory>) -> Result<(Session<Inventory>, EntityRef<Warehouse>), Error> {
    let s = home.session(principal(home, "owner", OWNER))?;
    let owner = s
        .act(Run::fresh(Post {
            ops: worth_query_decl::BoundedVec::new(vec![PostOp::InsertWarehouse { reorder: 5 }])
                .unwrap(),
        }))?
        .executed()?
        .0
        .warehouses[0];
    Ok((s, owner))
}
fn insert(
    s: &Session<Inventory>,
    warehouse: EntityRef<Warehouse>,
    posted: u64,
    delta: i64,
) -> Result<EntityRef<Movement>, Error> {
    Ok(s.act(Run::fresh(Post {
        ops: worth_query_decl::BoundedVec::new(vec![PostOp::InsertMovement {
            warehouse,
            bin: 7,
            posted,
            delta,
            until: None,
            unit_cost_cents: 50,
            adjustment: -3,
        }])
        .unwrap(),
    }))?
    .executed()?
    .0
    .movements[0])
}

#[test]
fn moves_deletes_and_tied_posts_are_deterministic_after_merge_and_reopen() -> Result<(), Error> {
    for workers in [1, 2, 8] {
        for reverse in [false, true] {
            let disk = RamDisk::new();
            let home = open(&disk, workers)?;
            let (s, owner) = setup(&home)?;
            let who = s.principal();
            let at = worth_query_decl::lowering::GroupRef::<ByBin>::new(owner, (7,));
            let moved = insert(&s, owner, 90, i64::MIN)?;
            let deleted = insert(&s, owner, 91, i64::MAX)?;
            assert_eq!(
                s.pin()?.reduction::<OnHand>(&at)?,
                Reduced::Complete(ExactSum::of(i64::MIN).combine(&ExactSum::of(i64::MAX)))
            );
            s.act(Run::fresh(Post {
                ops: worth_query_decl::BoundedVec::new(vec![
                    PostOp::SetMovementBin {
                        movement: moved,
                        bin: 8,
                    },
                    PostOp::DeleteMovement { movement: deleted },
                ])
                .unwrap(),
            }))?
            .executed()?;
            assert_eq!(
                s.pin()?.reduction::<OnHand>(&at)?,
                Reduced::Complete(ExactSum::empty())
            );
            assert_eq!(
                s.pin()?.reduction::<OnHand>(
                    &worth_query_decl::lowering::GroupRef::<ByBin>::new(owner, (8,))
                )?,
                Reduced::Complete(ExactSum::of(i64::MIN))
            );
            let branches = s.branches();
            let side = branches.create("side")?;
            let a = insert(&s, owner, 2, 4)?;
            branches.switch(side)?;
            let b = insert(&s, owner, 2, 5)?;
            insert(&s, owner, 1, -1)?;
            let source = if reverse {
                MAIN
            } else {
                branches.switch(MAIN)?;
                side
            };
            let review = branches.review(worth_query_host::ReviewTarget::Merge(source))?;
            branches.ref_transaction()?.land(review, None)?;
            let check = |s: &Session<Inventory>| -> Result<(), Error> {
                let pin = s.pin()?;
                assert_eq!(
                    pin.reduction::<Last>(&at)?,
                    Reduced::Complete(Latest(Some(if a.id() > b.id() { 4 } else { 5 })))
                );
                assert_eq!(
                    pin.reduction::<OnHand>(&at)?,
                    Reduced::Complete(
                        ExactSum::of(4)
                            .combine(&ExactSum::of(5))
                            .combine(&ExactSum::of(-1))
                    )
                );
                assert_eq!(pin.output::<BelowReorder>(owner)?, Some(false));
                Ok(())
            };
            check(&s)?;
            worth_query_ops::OpsHome::new(&home).checkpoint()?;
            drop(s);
            drop(home);
            let home = open(&disk, workers)?;
            let s = home.session(who)?;
            if reverse {
                s.branches().switch(side)?;
            }
            check(&s)?;
        }
    }
    Ok(())
}

#[derive(Clone, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "stock.broken")]
pub struct Broken(i64);
impl WorthSummary for Broken {
    const MAX_WIRE_BYTES: usize = 8;
    fn empty() -> Self {
        Self(0)
    }
    fn combine(&self, _: &Self) -> Self {
        self.clone()
    }
    fn samples() -> Vec<Self> {
        vec![Self(0), Self(1), Self(2)]
    }
}
impl ReductionLeaf<i64> for Broken {
    fn leaf(n: i64) -> Self {
        Self(n)
    }
}
#[derive(WorthReduction)]
#[worth(name="stock.unlawful",group=ByBin,leaf(Movement::DELTA),summary=Broken)]
pub struct Unlawful;
worth_program! {
    pub struct Invalid;
    name:"stock.invalid",


    declare: [Warehouse,Movement, StockRights, Unlawful],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn receipt(s: &Session<Inventory>, warehouse: EntityRef<Warehouse>, end: i64) -> Result<(), Error> {
    s.act(Run::fresh(Post {
        ops: worth_query_decl::BoundedVec::new(vec![PostOp::InsertMovement {
            warehouse,
            bin: 7,
            posted: 1,
            delta: 1,
            until: Some(worth_query_decl::Timestamp::from_unix_micros(end)),
            unit_cost_cents: 50,
            adjustment: -3,
        }])
        .unwrap(),
    }))?
    .executed()?;
    Ok(())
}

#[derive(WorthGroup)]
#[worth(name="stock.receipts",groups(Movement by (Movement::BIN, Movement::POSTED)))]
pub struct Receipts;
#[derive(WorthReduction)]
#[worth(name="stock.by_receipt",group=Receipts,leaf(Movement::DELTA),summary=ExactSum<Units>)]
pub struct ByReceipt;

mod inherited_disclosure;
mod reductions;

mod rights;
