//! A warehouse's reorder signal stays public to clerks. Cost never does.
use crate::suite::fixture::{budget, config, entrant, principal, OWNER, VIEWER};
use crate::suite::one_job::{runs, AskOnce};
use worth_query_decl::{
    encode_column, worth_program, BranchAuthorization, EntityRef, ExactSum, RebacPolicy, Reduced,
    ReductionLeaf, WorthAction, WorthBinaryValue, WorthGroup, WorthProducer, WorthReduction,
    WorthSchema, WorthSummary,
};
use worth_query_host::{
    CancellationSource, Error, ExecutionRequestPolicy, Home, RamDisk, RamMedia, Run, Session,
    SnapshotRead, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "stock.warehouse")]
pub struct Warehouse {
    pub reorder: i64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, worth_query_decl::WorthAbilities)]
#[worth(abilities = "stock.permissions")]
pub enum StockRights {
    Audit,
}

#[derive(WorthSchema)]
#[worth(entity="stock.movement",disclosed_with=Warehouse,via=warehouse)]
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
#[derive(WorthSchema)]
#[worth(entity = "stock.reservation", disclosed_with = Warehouse, via = warehouse)]
pub struct Reservation {
    pub warehouse: EntityRef<Warehouse>,
    pub bin: i64,
    pub quantity: i64,
    #[worth(sensitive, valid_until)]
    pub until: worth_query_decl::Timestamp,
}

#[derive(WorthGroup)]
#[worth(group = "stock.reservations", groups(Reservation by (Reservation::BIN)))]
pub struct Reservations;

#[derive(WorthReduction)]
#[worth(reduction = "stock.reserved", group = Reservations, leaf(Reservation::QUANTITY), summary = ExactSum<i64>)]
pub struct Reserved;

#[derive(WorthGroup)]
#[worth(group="stock.by_bin",groups(Movement by (Movement::BIN)))]
pub struct ByBin;

#[derive(WorthBinaryValue)]
#[worth(namespace = "stock.units")]
pub struct Units(pub i64);

#[derive(WorthReduction)]
#[worth(reduction="stock.on_hand",group=ByBin,ordered_by=Movement::POSTED,leaf(Movement::DELTA),summary=ExactSum<Units>)]
pub struct OnHand;

#[derive(WorthReduction)]
#[worth(reduction="stock.value",group=ByBin,leaf(Movement::UNIT_COST_CENTS),summary=ExactSum<i64>)]
pub struct StockValue;

#[derive(WorthReduction)]
#[worth(reduction="stock.adjustments",group=ByBin,leaf(Movement::ADJUSTMENT),summary=ExactSum<i64>)]
pub struct Adjustments;

// A noncommutative summary exposes both levels of the ordering contract.
#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "stock.latest")]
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
#[worth(reduction="stock.last",group=ByBin,ordered_by=Movement::POSTED,leaf(Movement::DELTA),summary=Latest)]
pub struct Last;

// Returns the price of the most recent receipt, ignoring withdrawals.
// The second input alone must protect the whole producer output.
impl ReductionLeaf<(i64, i64)> for Latest {
    fn leaf((delta, price): (i64, i64)) -> Self {
        Self((delta > 0).then_some(price))
    }
}
#[derive(WorthReduction)]
#[worth(reduction="stock.receipt_cost",group=ByBin,ordered_by=Movement::POSTED,
        leaf(Movement::DELTA,Movement::UNIT_COST_CENTS),summary=Latest)]
pub struct ReceiptCost;

#[derive(WorthProducer)]
#[worth(producer="stock.below",subject=Warehouse,reads(Warehouse::REORDER),reductions(OnHand),output=bool)]
pub struct BelowReorder;

#[derive(WorthProducer)]
#[worth(producer="stock.order",subject=Warehouse,uses(BelowReorder),output=bool)]
pub struct OrderNeeded;

#[derive(WorthProducer)]
#[worth(producer="stock.badge",evaluation=fresh,question=EntityRef<Warehouse>,uses(BelowReorder),output=bool)]
pub struct ReorderBadge;

impl worth_query_host::DisplayProducer for ReorderBadge {
    type Program = Inventory;
    type Subject = Warehouse;
    type Answer = bool;
}

#[derive(WorthSchema)]
#[worth(entity = "stock.decision", answers = ReorderBadge)]
pub struct Decision {
    pub warehouse: EntityRef<Warehouse>,
    #[worth(evidence)]
    pub asked: worth_query_decl::EvidenceRef<ReorderBadge>,
    #[worth(answer)]
    pub reorder: Option<bool>,
}

#[derive(WorthProducer)]
#[worth(producer="stock.expensive",subject=Warehouse,reductions(ReceiptCost),output=bool)]
pub struct Expensive;
type Cost = Reduced<ExactSum<i64>>;
#[derive(WorthProducer)]
#[worth(producer="stock.cost",evaluation=fresh,question=EntityRef<Warehouse>,reads(Warehouse::REORDER),memo(Warehouse::REORDER),reductions(StockValue),output=Cost)]
pub struct CostReading;

#[derive(WorthAction)]
#[worth(
    action = "stock.post",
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
    producers:[BelowReorder,OrderNeeded,ReorderBadge,Expensive,CostReading],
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

#[test]
fn moves_deletes_and_tied_posts_are_deterministic_after_merge_and_reopen() -> Result<(), Error> {
    for workers in [1, 2, 8] {
        for reverse in [false, true] {
            let disk = RamDisk::new();
            let home = open(&disk, workers)?;
            let (s, owner) = setup(&home)?;
            let who = s.principal();
            let at = worth_query_decl::GroupRef::<ByBin>::new(owner, (7,));
            let moved = insert(&s, owner, 90, i64::MIN)?;
            let deleted = insert(&s, owner, 91, i64::MAX)?;
            assert_eq!(
                s.pin()?.reduced::<OnHand>(&at)?,
                Reduced::Complete(ExactSum::of(i64::MIN).combine(&ExactSum::of(i64::MAX)))
            );
            s.act::<Post, _>(Run::Fresh, who, None, |d| {
                d.set(moved, Movement::BIN, 8)?;
                d.delete(deleted)
            })?
            .executed()?;
            assert_eq!(
                s.pin()?.reduced::<OnHand>(&at)?,
                Reduced::Complete(ExactSum::empty())
            );
            assert_eq!(
                s.pin()?
                    .reduced::<OnHand>(&worth_query_decl::GroupRef::<ByBin>::new(owner, (8,)))?,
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
            let review = branches.review(source)?;
            branches.ref_transaction()?.land(review, None)?;
            let check = |s: &Session<Inventory>| -> Result<(), Error> {
                let pin = s.pin()?;
                assert_eq!(
                    pin.reduced::<Last>(&at)?,
                    Reduced::Complete(Latest(Some(if a.id() > b.id() { 4 } else { 5 })))
                );
                assert_eq!(
                    pin.reduced::<OnHand>(&at)?,
                    Reduced::Complete(
                        ExactSum::of(4)
                            .combine(&ExactSum::of(5))
                            .combine(&ExactSum::of(-1))
                    )
                );
                assert_eq!(pin.produced::<BelowReorder>(owner)?, Some(false));
                Ok(())
            };
            check(&s)?;
            home.checkpoint()?;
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
#[worth(namespace = "stock.broken")]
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
#[worth(reduction="stock.unlawful",group=ByBin,leaf(Movement::DELTA),summary=Broken)]
pub struct Unlawful;
worth_program! {
    pub struct Invalid;
    name:"stock.invalid",
    abilities:[StockRights],
    entities:[Warehouse,Movement],
    reductions:[Unlawful],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn open_refuses_an_unlawful_summary() {
    assert!(matches!(
        Home::<Invalid>::builder(RamMedia::new(&RamDisk::new()), config()).open(),
        Err(Error::UnlawfulSummary {
            reduction: "stock.unlawful",
            ..
        })
    ));
}
#[test]
fn exact_endpoints_reach_the_count_cap_then_overflow() {
    for delta in [i64::MIN, i64::MAX] {
        let leaf = ExactSum::<Units>::of(delta);
        let full = (0..64).fold(ExactSum::empty(), |n, _| n.combine(&n).combine(&leaf));
        assert_eq!(
            full.total(),
            Some((u64::MAX, i128::from(u64::MAX) * i128::from(delta)))
        );
        assert_eq!(full.combine(&leaf).total(), None);
    }
}

#[test]
fn equal_cost_replays_the_current_member_deadline_on_a_memo_hit() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    let entry = insert(&s, owner, 1, 5)?;
    let mut display = s.live_display()?;
    let mut calls = 0;
    for end in [None, Some(1_000_004), Some(1_000_002)] {
        let until = end.map(Timestamp::from_unix_micros);
        if until.is_some() {
            s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
                d.set(entry, Movement::UNTIL, until)
            })?
            .executed()?;
        }
        let offer = offered(&mut display);
        let pin = offer.shown().pin();
        let ask = || pin.once::<CostReading>(owner);
        let (cost, ran) = runs::<_, CostReading, _>(&home, pin, ask);
        calls += ran;
        assert_eq!(cost?, Reduced::Complete(ExactSum::of(50)));
        assert_eq!(display.accept(offer)?, Accepted::Shown);
        assert_eq!(display.next_wake()?, until);
    }
    assert_eq!(calls, 1);
    Ok(())
}

#[test]
fn equal_required_output_inherits_the_current_reduction_deadline() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let home = open(&RamDisk::new(), 2)?;
    let (s, owner) = setup(&home)?;
    let entry = insert(&s, owner, 1, 5)?;
    let mut display = s.live_display()?;
    for end in [1_000_004, 1_000_002] {
        let until = Some(Timestamp::from_unix_micros(end));
        s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
            d.set(entry, Movement::UNTIL, until)
        })?
        .executed()?;
        let offer = offered(&mut display);
        assert_eq!(
            offer.shown().pin().produced::<BelowReorder>(owner)?,
            Some(false)
        );
        assert_eq!(display.accept(offer)?, Accepted::Shown);
        assert_eq!(display.next_wake()?, until);
    }
    Ok(())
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

#[test]
fn memo_hit_resolves_new_members_of_an_equal_output() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    let mut display = s.live_display()?;
    let mut calls = 0;
    for end in [1_000_004, 1_000_002] {
        receipt(&s, owner, end)?;
        let offer = offered(&mut display);
        let pin = offer.shown().pin();
        let ask = || pin.once::<ReorderBadge>(owner);
        let (below, ran) = runs::<_, ReorderBadge, _>(&home, pin, ask);
        assert!(below?);
        calls += ran;
        assert_eq!(calls, 1);
        assert_eq!(display.accept(offer)?, Accepted::Shown);
        assert_eq!(display.next_wake()?, Some(Timestamp::from_unix_micros(end)));
    }
    Ok(())
}

#[test]
fn chained_output_inherits_member_deadline_without_a_direct_reduction() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    receipt(&s, owner, 1_000_002)?;
    let mut display = s.live_display()?;
    let offer = offered(&mut display);
    assert_eq!(
        offer.shown().pin().produced::<OrderNeeded>(owner)?,
        Some(true)
    );
    assert_eq!(display.accept(offer)?, Accepted::Shown);
    assert_eq!(
        display.next_wake()?,
        Some(Timestamp::from_unix_micros(1_000_002))
    );
    Ok(())
}

#[test]
fn draft_hides_restricted_sums_even_for_an_empty_bucket() -> Result<(), Error> {
    use worth_query_decl::Ability;
    let home = open(&RamDisk::new(), 2)?;
    let (owner, warehouse) = setup(&home)?;
    let clerk = home.session(principal(&home, "clerk", &[Ability::Read, Ability::Commit]))?;
    let auditor = home.session(principal(
        &home,
        "auditor",
        &[Ability::Read, Ability::Commit, StockRights::Audit.ability()],
    ))?;
    let read = |actor: &Session<Inventory>, adjustment: bool| {
        actor
            .act::<Post, _>(Run::Fresh, actor.principal(), None, |draft| {
                let at = worth_query_decl::GroupRef::<ByBin>::new(warehouse, (7,));
                if adjustment {
                    draft.reduced::<Adjustments>(&at)
                } else {
                    draft.reduced::<StockValue>(&at)
                }
            })?
            .executed()
            .map(|(total, _)| total)
    };
    let check = |count, cost, adjustment| -> Result<(), Error> {
        for observed in [
            read(&clerk, false),
            read(&clerk, true),
            read(&owner, true),
            read(&auditor, false),
        ] {
            assert!(
                matches!(observed, Err(Error::Withheld { .. })),
                "{observed:?}"
            );
        }
        assert_eq!(read(&owner, false)?, (count, cost));
        assert_eq!(read(&auditor, true)?, (count, adjustment));
        Ok(())
    };
    check(0, 0, 0)?;
    let entry = insert(&owner, warehouse, 1, 1)?;
    check(1, 50, -3)?;
    // Reverse both signs without changing any field the clerk can see.
    owner
        .act::<Post, _>(Run::Fresh, owner.principal(), None, |draft| {
            draft.set(entry, Movement::UNIT_COST_CENTS, -50)?;
            draft.set(entry, Movement::ADJUSTMENT, 3)
        })?
        .executed()?;
    check(1, -50, 3)
}

#[test]
fn a_carried_badge_tracks_entering_and_departing_deadlines() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::{Accepted, DisplayQuestion};
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    receipt(&s, owner, 1_000_004)?;
    let mut display = s.live_display()?;
    let mut question = DisplayQuestion::<ReorderBadge>::new();
    let mut starts = 0;
    let mut show = |end| -> Result<(), Error> {
        let offer = offered(&mut display);
        question.want(offer.shown(), owner, |_, value, _| {
            assert!(value);
            starts += 1;
            Ok(())
        })?;
        assert_eq!(display.accept(offer)?, Accepted::Shown);
        assert_eq!(display.next_wake()?, Some(Timestamp::from_unix_micros(end)));
        Ok(())
    };
    show(1_000_004)?;
    let earlier = insert(&s, owner, 2, 0)?;
    s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
        d.set(
            earlier,
            Movement::UNTIL,
            Some(Timestamp::from_unix_micros(1_000_002)),
        )
    })?
    .executed()?;
    show(1_000_002)?;
    s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
        d.set(earlier, Movement::BIN, 8)
    })?
    .executed()?;
    show(1_000_004)?;
    assert_eq!(starts, 3);
    Ok(())
}

#[test]
fn large_groups_keep_complete_evidence_for_display_memo_and_draft() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::{Accepted, DisplayQuestion};
    let home = open(&RamDisk::new(), 2)?;
    let (s, warehouse) = setup(&home)?;
    let end = Timestamp::from_unix_micros(1_000_009);
    s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
        for posted in 0..5000 {
            d.insert(Movement {
                warehouse,
                bin: 7,
                posted,
                delta: 1,
                until: Some(end),
                unit_cost_cents: 10,
                adjustment: -3,
            })?;
        }
        Ok(())
    })?
    .executed()?;
    let mut display = s.live_display()?;
    let mut question = DisplayQuestion::<ReorderBadge>::new();
    let offer = offered(&mut display);
    question.want(offer.shown(), warehouse, |_, below, _| {
        assert!(!below);
        Ok(())
    })?;
    assert_eq!(display.accept(offer)?, Accepted::Shown);
    assert_eq!(display.next_wake()?, Some(end));
    let pin = s.pin()?;
    let (answer, ran) =
        runs::<_, ReorderBadge, _>(&home, &pin, || pin.once::<ReorderBadge>(warehouse));
    assert_eq!((answer?, ran), (false, 0));
    s.act::<Post, _>(Run::Fresh, warehouse.id(), None, |d| {
        d.ask::<Decision>(warehouse).map(drop)
    })?
    .executed()?;
    Ok(())
}

#[test]
fn undisclosed_cost_members_cannot_change_a_clerks_wake() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    let clerk = home.session(principal(&home, "clerk", VIEWER))?;
    for end in [1_000_008, 1_000_002] {
        receipt(&s, owner, end)?;
        for (viewer, visible) in [(&clerk, false), (&s, true)] {
            let mut display = viewer.live_display()?;
            let offer = offered(&mut display);
            let value = offer.shown().pin().once::<CostReading>(owner)?;
            assert_eq!(matches!(value, Reduced::Complete(_)), visible);
            assert_eq!(display.accept(offer)?, Accepted::Shown);
            assert_eq!(
                display.next_wake()?,
                visible.then_some(Timestamp::from_unix_micros(end))
            );
        }
    }
    Ok(())
}

#[test]
fn a_public_reduction_keeps_sensitive_member_deadlines_private() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;

    let twin = |micros| -> Result<Vec<u8>, Error> {
        let home = open(&RamDisk::new(), 1)?;
        let (owner, warehouse) = setup(&home)?;
        let clerk = home.session(principal(&home, "clerk", VIEWER))?;
        let until = Timestamp::from_unix_micros(micros);
        owner
            .act::<Post, _>(Run::Fresh, owner.principal(), None, |d| {
                d.insert(Reservation {
                    warehouse,
                    bin: 7,
                    quantity: 3,
                    until,
                })
            })?
            .executed()?;
        let at = worth_query_decl::GroupRef::<Reservations>::new(warehouse, (7,));
        let observe = |viewer: &Session<Inventory>, wake| -> Result<Vec<u8>, Error> {
            let mut display = viewer.live_display()?;
            let offer = offered(&mut display);
            let total = offer.shown().pin().reduced::<Reserved>(&at)?;
            assert_eq!(total, Reduced::Complete(ExactSum::of(3)));
            assert_eq!(display.accept(offer)?, Accepted::Shown);
            let next = display.next_wake()?;
            assert_eq!(next, wake);
            Ok(encode_column(&(total, next))?.into_vec())
        };
        observe(&owner, Some(until))?;
        observe(&clerk, None)
    };
    assert_eq!(twin(1_000_002)?, twin(1_000_008)?);
    Ok(())
}

#[test]
fn a_cold_group_skips_expired_deadlines_and_drops_departed_members() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let disk = RamDisk::new();
    let home = open(&disk, 1)?;
    let (s, owner) = setup(&home)?;
    let who = s.principal();
    receipt(&s, owner, 1_000_000)?;
    receipt(&s, owner, 1_000_009)?;
    let early = insert(&s, owner, 2, 0)?;
    s.act::<Post, _>(Run::Fresh, who, None, |d| {
        d.set(
            early,
            Movement::UNTIL,
            Some(Timestamp::from_unix_micros(1_000_004)),
        )
    })?
    .executed()?;
    home.checkpoint()?;
    drop(s);
    drop(home);
    let home = open(&disk, 1)?;
    let s = home.session(who)?;
    let mut display = s.live_display()?;
    for end in [1_000_004, 1_000_009] {
        if end == 1_000_009 {
            s.act::<Post, _>(Run::Fresh, who, None, |d| d.set(early, Movement::BIN, 9))?
                .executed()?;
        }
        let offer = offered(&mut display);
        assert!(offer.shown().pin().once::<ReorderBadge>(owner)?);
        assert_eq!(display.accept(offer)?, Accepted::Shown);
        assert_eq!(display.next_wake()?, Some(Timestamp::from_unix_micros(end)));
    }
    Ok(())
}

#[derive(WorthGroup)]
#[worth(group="stock.receipts",groups(Movement by (Movement::BIN, Movement::POSTED)))]
pub struct Receipts;
#[derive(WorthReduction)]
#[worth(reduction="stock.by_receipt",group=Receipts,leaf(Movement::DELTA),summary=ExactSum<Units>)]
pub struct ByReceipt;

#[test]
fn a_draft_reads_the_entire_tuple_before_and_after_a_move() -> Result<(), Error> {
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    let row = insert(&s, owner, 9, 5)?;
    insert(&s, owner, 10, 11)?;
    let from = worth_query_decl::GroupRef::<Receipts>::new(owner, (7, 9));
    let to = worth_query_decl::GroupRef::<Receipts>::new(owner, (7, 10));
    s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
        assert_eq!(d.reduced::<ByReceipt>(&from)?, (1, 5));
        d.set(row, Movement::POSTED, 10)?;
        assert_eq!(d.reduced::<ByReceipt>(&from)?, (0, 0));
        assert_eq!(d.reduced::<ByReceipt>(&to)?, (2, 16));
        Ok(())
    })?
    .executed()?;
    let Reduced::Complete(summary) = s.pin()?.reduced::<ByReceipt>(&to)? else {
        panic!("owner lost the group")
    };
    assert_eq!(summary.total(), Some((2, 16)));
    Ok(())
}
