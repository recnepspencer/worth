//! A desk owns its settlement order, cash entries and persistent position names.
use crate::FundProgram;
use worth_query_decl::*;
use worth_query_host::{
    Acted, ChargedBytes, CommitId, Error, HomeBuilder, NamePlan, Receipt, Run, Session,
};

#[derive(WorthSchema)]
#[worth(entity = "fund.fund", structural)]
pub struct Fund {
    pub name: Label<64>,
}

#[derive(WorthSchema)]
#[worth(entity = "fund.limited_partner", disclosed_with = Fund)]
pub struct LimitedPartner {
    pub fund: EntityRef<Fund>,
    #[worth(sensitive)]
    pub management_fee_bps: u32,
}

/// Owns is homogeneous. The directory records the tier of each node.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "fund.tier", structural)]
#[repr(u8)]
pub enum DeskKind {
    Fund = 1,
    SubFund = 2,
    Trading = 3,
}

#[derive(WorthSchema)]
#[worth(entity = "fund.desk", disclosed_with = Fund)]
pub struct Desk {
    pub kind: DeskKind,
    pub fund: EntityRef<Fund>,
    pub name: Label<64>,
    /// The private allocation included in look-through exposure.
    #[worth(sensitive)]
    pub alpha_cents: i64,
}

/// WORTH partitions emitted addresses at a disclosure root. Each desk
/// has a separate settlement account, linked to its fund directory entry.
#[derive(WorthSchema)]
#[worth(entity = "fund.account", unique(desk))]
pub struct DeskAccount {
    #[worth(link = AccountDesk)]
    pub desk: EntityRef<Desk>,
}
#[derive(WorthSchema)]
#[worth(
    relation = "fund.account_desk",
    from = DeskAccount,
    to = Desk,
    max_out = 1,
    on_delete = block
)]
pub struct AccountDesk;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "fund.allocation", structural)]
#[repr(u8)]
pub enum Allocation {
    Fill = 1,
    Split {
        first: u64,
        second: u64,
        first_cents: i64,
    } = 2,
    Consolidate {
        first: u64,
        second: u64,
    } = 3,
}

#[derive(WorthSchema)]
#[worth(entity = "fund.trade", disclosed_with = DeskAccount)]
pub struct Trade {
    pub desk: EntityRef<DeskAccount>,
    pub rank: u64,
    pub ticket: u64,
    /// Hundredths of the desk's base currency, including for yen desks.
    pub value_cents: i64,
    pub allocation: Allocation,
    /// Maturity in days and moneyness in percent.
    pub risk_bucket: SpatialBox<2>,
    pub note: Label<64>,
    pub mark: i64,
}

#[derive(WorthSchema)]
#[worth(relation = "fund.membership", from = Trade, to = DeskAccount)]
pub struct Membership;
#[derive(WorthSchema)]
#[worth(relation = "fund.precedes", from = Trade, to = Trade)]
pub struct Precedes;
#[derive(WorthReach)]
#[worth(
    reach = "fund.settlement_dep",
    over = Trade,
    along(Precedes),
    rows = 4096,
    edges = 16384
)]
pub struct SettlementDep;
#[derive(WorthReach)]
#[worth(reach = "fund.short_probe", over = Trade, along(Precedes), rows = 2, edges = 1)]
pub struct ShortProbe;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(key = "fund.lot", version = 1, life = owner)]
pub struct LotKey(pub u64);

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(key = "fund.fill_occurrence", version = 1)]
pub struct FillOccurrence(pub EntityRef<Trade>);

#[derive(WorthSchema)]
#[worth(
    entity = "fund.position",
    disclosed_with = DeskAccount,
    via = desk,
    emitted_key = LotKey
)]
pub struct PositionLot {
    pub desk: EntityRef<DeskAccount>,
    #[worth(public_projection)]
    pub number: u64,
    pub value_cents: i64,
    pub risk_bucket: SpatialBox<2>,
}
#[derive(WorthMultikeyIndex)]
#[worth(index = "fund.risk_buckets", on = PositionLot, spatial(risk_bucket))]
pub struct RiskBuckets;

#[derive(WorthSchema)]
#[worth(entity = "fund.cash", disclosed_with = DeskAccount, via = desk, emitted_key = LotKey)]
pub struct CashLedger {
    pub desk: EntityRef<DeskAccount>,
    pub cents: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "fund.roles")]
#[repr(u16)]
pub enum LotRole {
    Fill = 1,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "fund.fill", role = LotRole)]
pub struct Fill {
    pub number: u64,
}
#[derive(WorthNamingScheme)]
#[worth(scheme = "fund.lots", entity = PositionLot, role = LotRole, split(Fill = Fill))]
pub struct LotNames;

#[derive(WorthSchema)]
#[worth(entity = "fund.hedge", disclosed_with = DeskAccount, via = buyer)]
pub struct Hedge {
    pub buyer: EntityRef<DeskAccount>,
    #[worth(link = HedgesAt)]
    pub desk: EntityRef<DeskAccount>,
    #[worth(within = desk, on_broken = ask, standing = lot_standing)]
    pub target_lot: NamedRef<LotNames>,
    pub lot_standing: NameStanding,
}
#[derive(WorthSchema)]
#[worth(
    relation = "fund.hedges_at",
    from = Hedge,
    to = DeskAccount,
    max_out = 1,
    on_delete = block,
    target_ability = Read
)]
pub struct HedgesAt;
#[derive(WorthReferenceGate)]
#[worth(gate = "fund.close_references")]
pub struct PeriodCloseReferences;
pub struct ClosePolicy;
impl WorthBranchPolicy for ClosePolicy {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "fund.close_policy",
        &[BranchGateDecl::reference::<PeriodCloseReferences>()],
        &[],
    );
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "fund.risk_refusal", structural)]
pub enum RiskRefusal {
    #[worth(say = "settlement would be cyclic")]
    Cyclic,
    #[worth(say = "valuation exceeds the supported range")]
    Overflow,
    #[worth(say = "missing settlement")]
    Missing,
    #[worth(say = "the answer does not match the portfolio")]
    Invalid,
}

#[derive(WorthProducer)]
#[worth(
    producer = "fund.settle",
    subject = Trade,
    rank = Trade::RANK,
    owner = Trade::DESK,
    incoming(Precedes),
    reaches(SettlementDep),
    reads(Trade::{TICKET, VALUE_CENTS, ALLOCATION, RISK_BUCKET}),
    emits(PositionLot, CashLedger),
    output = i64,
    refusal = RiskRefusal
)]
pub struct TradeSettle;

#[derive(WorthSchema)]
#[worth(entity = "fund.book", disclosed_with = DeskAccount)]
pub struct Book {
    pub desk: EntityRef<DeskAccount>,
    pub limit_cents: i64,
    pub watch: SpatialBox<2>,
}

#[derive(WorthGroup)]
#[worth(group = "fund.by_desk", groups(PositionLot by (PositionLot::DESK)))]
pub struct ByDesk;
#[derive(WorthReduction)]
#[worth(
    reduction = "fund.nav",
    group = ByDesk,
    leaf(PositionLot::VALUE_CENTS),
    summary = ExactSum<i64>
)]
pub struct DeskNav;
#[derive(WorthProducer)]
#[worth(
    producer = "fund.exposure",
    subject = Book,
    reads(Book::{DESK, WATCH}, PositionLot::VALUE_CENTS),
    probes(RiskBuckets),
    reductions(DeskNav),
    output = Exposure,
    refusal = RiskRefusal
)]
pub struct BookExposure;
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "fund.exposure_totals", structural)]
pub struct Exposure {
    pub net_cents: i64,
    pub bucket_gross_cents: i128,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "fund.within_limits", structural)]
pub struct WithinLimits(pub i64);
#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "fund.limit_breach", structural)]
pub enum LimitBreach {
    #[worth(say = "gross exposure over limit")]
    Over,
    #[worth(say = "exposure unavailable")]
    Unknown,
}
#[derive(WorthProducer)]
#[worth(
    producer = "fund.risk_check",
    subject = Book,
    reads(Book::LIMIT_CENTS),
    uses(BookExposure),
    check(pass = WithinLimits, fail = LimitBreach)
)]
pub struct RiskLimitCheck;
#[derive(WorthProducer)]
#[worth(producer = "fund.margin", subject = Book, uses(RiskLimitCheck), output = bool)]
pub struct MarginCallActive;
#[derive(WorthProducer)]
#[worth(
    producer = "fund.collateral_required",
    subject = Book,
    reads(Book::LIMIT_CENTS),
    uses(MarginCallActive),
    output = i64
)]
pub struct CollateralRequired;

#[derive(WorthAction)]
#[worth(action = "fund.order", writes(Trade, Membership, Precedes))]
pub struct TradeOrder {}
#[derive(WorthAction)]
#[worth(action = "fund.book_hedge", writes(Hedge, HedgesAt))]
pub struct BookHedge {}
#[derive(WorthQuery)]
#[worth(query = "fund.positions", from = PositionLot, public, order_by(number))]
pub struct Positions;

pub(crate) fn install(builder: HomeBuilder<FundProgram>) -> HomeBuilder<FundProgram> {
    builder
        .footprint(Trade::RANK, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<TradeSettle>(|r, t, rows| {
            for prior in r.incoming::<Precedes>(t)? {
                if r.reaches::<SettlementDep>(t, prior)? {
                    return Err(RiskRefusal::Cyclic.into());
                }
            }
            let ticket = r.field(t, Trade::TICKET)?;
            let value = r.field(t, Trade::VALUE_CENTS)?;
            let risk_bucket = r.field(t, Trade::RISK_BUCKET)?;
            let mut place = |number, value_cents, plan| {
                let slot = rows.put(
                    LotKey(number),
                    NewPositionLot {
                        number,
                        value_cents,
                        risk_bucket,
                    },
                )?;
                rows.name(slot, plan)
            };
            match r.field(t, Trade::ALLOCATION)? {
                Allocation::Fill => place(
                    ticket,
                    value,
                    NamePlan::renewable_birth::<LotNames>(&FillOccurrence(t)),
                )?,
                Allocation::Split {
                    first,
                    second,
                    first_cents,
                } => {
                    let other = value
                        .checked_sub(first_cents)
                        .ok_or(RiskRefusal::Overflow)?;
                    for (number, cents) in [(first, first_cents), (second, other)] {
                        place(
                            number,
                            cents,
                            NamePlan::split::<LotNames, _>(
                                LotKey(ticket),
                                LotRole::Fill,
                                Fill { number },
                            ),
                        )?;
                    }
                }
                Allocation::Consolidate { first, second } => place(
                    ticket,
                    value,
                    NamePlan::merge(&[LotKey(first), LotKey(second)]),
                )?,
            }
            rows.put(
                LotKey(ticket),
                NewCashLedger {
                    cents: value.checked_neg().ok_or(RiskRefusal::Overflow)?,
                },
            )?;
            Ok(value)
        })
        .produce::<BookExposure>(|r, book| {
            let desk = r.field(book, Book::DESK)?;
            let probe = worth_query_decl::IndexProbe::overlapping(r.field(book, Book::WATCH)?)
                .map_err(|_| RiskRefusal::Invalid)?;
            let (nav, gross) = r.with_work(|reads, work| {
                let nav = reads
                    .reduced::<DeskNav>(&GroupRef::new(desk, (desk,)))?
                    .total();
                let mut gross = 0_i128;
                for lot in reads.probe::<RiskBuckets>(desk, &probe)? {
                    work.charge(1, ChargedBytes::ZERO)?;
                    gross += i128::from(reads.field(lot, PositionLot::VALUE_CENTS)?).abs();
                }
                Ok((nav, gross))
            })?;
            let (_, cents) = nav.ok_or(RiskRefusal::Overflow)?;
            Ok(Exposure {
                net_cents: i64::try_from(cents).map_err(|_| RiskRefusal::Overflow)?,
                bucket_gross_cents: gross,
            })
        })
        .produce::<RiskLimitCheck>(|r, book| {
            let limit = r.field(book, Book::LIMIT_CENTS)?;
            Ok(match r.output::<BookExposure>(book)? {
                Some(value)
                    if i128::from(value.net_cents)
                        .abs()
                        .max(value.bucket_gross_cents)
                        <= i128::from(limit) =>
                {
                    Verdict::Proved(WithinLimits(value.net_cents))
                }
                Some(_) => Verdict::Refuted(LimitBreach::Over),
                None => Verdict::Undecided(LimitBreach::Unknown),
            })
        })
        .produce::<MarginCallActive>(|r, book| {
            Ok(!matches!(
                r.output::<RiskLimitCheck>(book)?,
                Some(Verdict::Proved(_))
            ))
        })
        .produce::<CollateralRequired>(|r, book| {
            Ok(if r.output::<MarginCallActive>(book)?.unwrap_or(true) {
                r.field(book, Book::LIMIT_CENTS)?.max(0)
            } else {
                0
            })
        })
}

/// Add an ordering constraint only when the reverse path is absent.
/// An incomplete walk propagates to the caller, leaving the graph alone.
pub fn precede(
    s: &Session<FundProgram>,
    first: EntityRef<Trade>,
    next: EntityRef<Trade>,
) -> Result<Acted<()>, Error> {
    s.act::<TradeOrder, _>(Run::Fresh, first.id(), None, |d| {
        if d.reaches::<SettlementDep>(next, first)? {
            return Err(Error::Invariant {
                rule: "fund.precedes",
                message: "settlement would be cyclic".into(),
            });
        }
        d.relate::<Precedes>(first, next)
    })
}

pub struct CancelledTrade(CommitId);

pub fn cancel_trade(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
) -> Result<CancelledTrade, Error> {
    let (_, receipt) = s
        .act::<TradeOrder, _>(Run::Fresh, trade.id(), None, |d| d.delete(trade))?
        .executed()?;
    receipt
        .commit()
        .map(CancelledTrade)
        .ok_or(Error::NotFound(trade.id()))
}

pub fn reinstate_trade(
    s: &Session<FundProgram>,
    cancellation: CancelledTrade,
) -> Result<Receipt, Error> {
    s.branches().revert_commit(cancellation.0)
}

/// Change the settlement partition and its ordering membership together.
pub fn rebook(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
    destination: EntityRef<DeskAccount>,
) -> Result<Acted<Vec<EntityRef<Trade>>>, Error> {
    s.act::<TradeOrder, _>(Run::Fresh, trade.id(), None, |d| {
        let mut moved = d.row(trade)?;
        let source = moved.desk;
        let from = d.row(source)?.desk;
        let to = d.row(destination)?.desk;
        if from == to || d.field(from, Desk::FUND)? != d.field(to, Desk::FUND)? {
            return Err(Error::Invariant {
                rule: "fund.rebook",
                message: "choose a sibling desk".into(),
            });
        }
        // Test both adjacency predicates on the transaction's tracked prefix.
        d.edit_ordered(
            &[trade],
            |view, &id| {
                Ok(view.neighbors::<Precedes>(id, 0)?.truncated()
                    || view.neighbors_in::<Precedes>(id, 0)?.truncated())
            },
            |_, linked| {
                if linked {
                    return Err(Error::Invariant {
                        rule: "fund.rebook",
                        message: "release settlement dependencies before rebooking".into(),
                    });
                }
                Ok(())
            },
        )?;
        // Class membership is immutable. Preserve each live fill, with a
        // new authored occurrence at the receiving desk. A hedge scoped
        // to the original desk then needs an explicit choice.
        d.delete(trade)?;
        let fills = match moved.allocation {
            Allocation::Fill | Allocation::Consolidate { .. } => {
                vec![(moved.ticket, moved.value_cents)]
            }
            Allocation::Split {
                first,
                second,
                first_cents,
            } => {
                let remainder =
                    moved
                        .value_cents
                        .checked_sub(first_cents)
                        .ok_or_else(|| Error::Invariant {
                            rule: "fund.rebook",
                            message: "split amount overflows".into(),
                        })?;
                vec![(first, first_cents), (second, remainder)]
            }
        };
        moved.desk = destination;
        moved.allocation = Allocation::Fill;
        let mut booked = Vec::new();
        for (ticket, value_cents) in fills {
            let next = d.insert(Trade {
                ticket,
                value_cents,
                note: moved.note.clone(),
                ..moved
            })?;
            d.relate::<Membership>(next, destination)?;
            booked.push(next);
        }
        Ok(booked)
    })
}
