//! A warehouse's reorder signal stays public to clerks. Cost never does.
use crate::suite::fixture::{budget, config, entrant, principal, OWNER, VIEWER};
use crate::suite::one_job::{runs, AskOnce};
use worth_query_decl::{
    encode_column, worth_program, BranchAuthorization, EntityRef, ExactSum, RebacPolicy, Reduced,
    ReductionLeaf, WorthAction, WorthBinaryValue, WorthEntity, WorthGroup, WorthProducer,
    WorthReduction, WorthSummary,
};
use worth_query_host::{
    CancellationSource, Error, ExecutionRequestPolicy, Home, RamDisk, RamMedia, Run, Session, MAIN,
};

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

impl worth_query_host::DisplayProducer for ReorderBadge {
    type Program = Inventory;
    type Subject = Warehouse;
    type Answer = bool;
}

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

#[derive(WorthAction)]
#[worth(
    name = "stock.post",
    writes(Warehouse, Movement, Decision, Reservation)
)]
pub struct Post {}

worth_query_decl::worth_part! {
    pub struct Totals;
    reductions:[OnHand,StockValue,Last,ReceiptCost,Adjustments,Reserved,ByReceipt],
}
worth_program! {
    pub struct Inventory;
    name:"stock.inventory",
    entities:[Warehouse,Movement,Decision,Reservation],
    actions:[Post],
    parts:[Totals],
    abilities:[StockRights],
    producers: [BelowReorder, OrderNeeded, Expensive], recipes: [ReorderBadge, CostReading],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, workers: usize) -> Result<Home<Inventory>, Error> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    Ok(Home::<Inventory>::builder(
        RamMedia::new(disk),
        config().workers(policy).memo_budget(
            worth_query_host::MemoBudget::default()
                .reading_units(64)
                .unwrap(),
        ),
    )
    .produce::<BelowReorder>(|reads, owner| {
        let total =
            reads.reduced::<OnHand>(&worth_query_decl::GroupRef::<ByBin>::new(owner, (7,)))?;
        Ok(total.total().unwrap().1 < i128::from(reads.field(owner, Warehouse::REORDER)?))
    })
    .produce::<OrderNeeded>(|reads, owner| Ok(reads.output::<BelowReorder>(owner)?.unwrap()))
    .produce::<Expensive>(|reads, owner| {
        let latest =
            reads.reduced::<ReceiptCost>(&worth_query_decl::GroupRef::<ByBin>::new(owner, (7,)))?;
        Ok(latest.0.is_some_and(|price| price > 40))
    })
    .recipe::<ReorderBadge>(|c, owner| Ok(c.produced::<BelowReorder, _>(*owner)?.unwrap()))
    .recipe::<CostReading>(|c, owner| {
        Ok(c.reduced::<StockValue>(&worth_query_decl::GroupRef::<ByBin>::new(*owner, (7,)))?)
    })
    .open()?
    .0)
}

fn setup(home: &Home<Inventory>) -> Result<(Session<Inventory>, EntityRef<Warehouse>), Error> {
    let s = home.session(principal(home, "owner", OWNER))?;
    let owner = s
        .act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
            d.insert(Warehouse { reorder: 5 })
        })?
        .executed()?
        .0;
    Ok((s, owner))
}
fn insert(
    s: &Session<Inventory>,
    warehouse: EntityRef<Warehouse>,
    posted: u64,
    delta: i64,
) -> Result<EntityRef<Movement>, Error> {
    Ok(s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
        d.insert(Movement {
            warehouse,
            bin: 7,
            posted,
            delta,
            until: None,
            unit_cost_cents: 50,
            adjustment: -3,
        })
    })?
    .executed()?
    .0)
}

#[test]
fn rights_alone_decide_disclosure_and_hidden_edits_never_wake_a_reading() -> Result<(), Error> {
    let home = open(&RamDisk::new(), 2)?;
    let (s, owner) = setup(&home)?;
    let clerk = home.session(principal(&home, "clerk", VIEWER))?;
    let outside = home.session(entrant(&home, "outside"))?;
    let at = worth_query_decl::GroupRef::<ByBin>::new(owner, (7,));
    let mut calls = 0;
    let mut observations = Vec::new();
    for count in [0, 1, 3] {
        for n in (count / 2)..count {
            insert(&s, owner, n, 2)?;
        }
        let diagnostics = home.diagnostics();
        let before = diagnostics.reduction_reads();
        assert_eq!(diagnostics.reading_stats().marked, 0);
        let job = clerk.compute_job(budget(100_000, 1 << 20), CancellationSource::new().token())?;
        let (hidden, work) = job.run(|ctx| ctx.snapshot().reduced::<StockValue>(&at))?;
        assert_eq!(hidden, Reduced::Undisclosed);
        observations.push((encode_column(&hidden).unwrap().into_vec(), work));
        assert_eq!(outside.pin()?.reduced::<OnHand>(&at)?, Reduced::Undisclosed);
        let pin = clerk.pin()?;
        let ask = || pin.once::<CostReading>(owner);
        let (cost, ran) = runs::<_, CostReading, _>(&home, &pin, ask);
        assert_eq!(cost?, Reduced::Undisclosed);
        calls += ran;
        assert_eq!(calls, 1);
        assert_eq!(pin.reduced::<ReceiptCost>(&at)?, Reduced::Undisclosed);
        assert_eq!(diagnostics.reduction_reads(), before);
        assert_eq!(pin.produced::<BelowReorder>(owner)?, Some(count < 3));
        assert!(matches!(
            pin.produced::<Expensive>(owner),
            Err(Error::Withheld { .. })
        ));
        let expected = (0..count).fold(ExactSum::empty(), |a, _| a.combine(&ExactSum::of(2)));
        assert_eq!(pin.reduced::<OnHand>(&at)?, Reduced::Complete(expected));
        assert_eq!(diagnostics.reduction_reads(), before + 1);
        let Reduced::Complete(cost) = s.pin()?.reduced::<StockValue>(&at)? else {
            panic!("owner lost cost")
        };
        assert_eq!(s.pin()?.produced::<Expensive>(owner)?, Some(count > 0));
        assert_eq!(cost.total(), Some((count, i128::from(count) * 50)));
    }
    assert!(observations.windows(2).all(|w| w[0] == w[1]));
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
    abilities:[StockRights],
    entities:[Warehouse,Movement],
    reductions:[Unlawful],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn receipt(s: &Session<Inventory>, warehouse: EntityRef<Warehouse>, end: i64) -> Result<(), Error> {
    s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
        d.insert(Movement {
            warehouse,
            bin: 7,
            posted: 1,
            delta: 1,
            until: Some(worth_query_decl::Timestamp::from_unix_micros(end)),
            unit_cost_cents: 50,
            adjustment: -3,
        })
    })?
    .executed()?;
    Ok(())
}

#[derive(WorthGroup)]
#[worth(name="stock.receipts",groups(Movement by (Movement::BIN, Movement::POSTED)))]
pub struct Receipts;
#[derive(WorthReduction)]
#[worth(name="stock.by_receipt",group=Receipts,leaf(Movement::DELTA),summary=ExactSum<Units>)]
pub struct ByReceipt;

mod reduction_reads;

mod group_changes;
