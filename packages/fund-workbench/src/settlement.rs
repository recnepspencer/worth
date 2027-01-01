//! A desk owns its settlement order, cash entries and persistent position names.
use crate::FundProgram;
use worth_query_decl::*;
use worth_query_host::{Acted, ChargedBytes, CommitId, Draft, Error, Receipt, Run, Session};
use worth_query_open::{NamePlan, ProducerReads, RowSet, Unproduced};

#[worth_query_decl::entity(name = "fund.fund", structural)]
pub struct Fund {
    pub name: Label<64>,
}

#[derive(WorthEntity)]
#[worth(name = "fund.limited_partner", disclosed_with = Fund)]
pub struct LimitedPartner {
    pub fund: EntityRef<Fund>,
    #[worth(sensitive)]
    pub management_fee_bps: u32,
}

/// Owns is homogeneous. The directory records the tier of each node.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.tier", structural)]
#[repr(u8)]
pub enum DeskKind {
    Fund = 1,
    SubFund = 2,
    Trading = 3,
}

#[worth_query_decl::entity(name = "fund.desk", disclosed_with = Fund)]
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
#[worth_query_decl::entity(name = "fund.account", unique(desk))]
pub struct DeskAccount {
    #[worth(fk(name = "fund.account_desk", on_delete = block))]
    pub desk: EntityRef<Desk>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.allocation", structural)]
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

#[derive(WorthEntity)]
#[worth(name = "fund.trade", disclosed_with = DeskAccount)]
pub struct Trade {
    pub desk: EntityRef<DeskAccount>,
    #[worth(rank(group = Membership, along(Precedes)))]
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

#[derive(WorthRelation)]
#[worth(name = "fund.membership", from = Trade, to = DeskAccount)]
pub struct Membership;
#[derive(WorthRelation)]
#[worth(name = "fund.precedes", from = Trade, to = Trade)]
pub struct Precedes;
#[derive(WorthReach)]
#[worth(name = "fund.settlement_dep", over = Trade, along(Precedes), rows = 4096, edges = 16384)]
pub struct SettlementDep;
#[derive(WorthReach)]
#[worth(name = "fund.short_probe", over = Trade, along(Precedes), rows = 2, edges = 1)]
pub struct ShortProbe;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name = "fund.lot", version = 1, life = owner)]
pub struct LotKey(pub u64);

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name = "fund.fill_occurrence", version = 1)]
pub struct FillOccurrence(pub EntityRef<Trade>);

#[derive(WorthEntity)]
#[worth(name = "fund.position", disclosed_with = DeskAccount, via = desk, emitted_key = LotKey)]
pub struct PositionLot {
    pub desk: EntityRef<DeskAccount>,
    #[worth(public_projection)]
    pub number: u64,
    pub value_cents: i64,
    #[worth(index(spatial, name = "fund.risk_buckets", handle = RiskBuckets))]
    pub risk_bucket: SpatialBox<2>,
}

#[derive(WorthEntity)]
#[worth(name = "fund.cash", disclosed_with = DeskAccount, via = desk, emitted_key = LotKey)]
pub struct CashLedger {
    pub desk: EntityRef<DeskAccount>,
    pub cents: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "fund.roles")]
#[repr(u16)]
pub enum LotRole {
    Fill = 1,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "fund.fill", role = LotRole)]
pub struct Fill {
    pub number: u64,
}
#[derive(WorthNamingScheme)]
#[worth(name = "fund.lots", entity = PositionLot, role = LotRole, split(Fill = Fill))]
pub struct LotNames;

#[derive(WorthEntity)]
#[worth(name = "fund.hedge", disclosed_with = DeskAccount, via = buyer)]
pub struct Hedge {
    pub buyer: EntityRef<DeskAccount>,
    #[worth(fk(name = "fund.hedges_at", on_delete = block, target_ability = Read))]
    pub desk: EntityRef<DeskAccount>,
    #[worth(within = desk, on_broken = ask, standing = lot_standing)]
    pub target_lot: NamedRef<LotNames>,
    pub lot_standing: NameStanding,
}

#[derive(WorthReferenceGate)]
#[worth(name = "fund.close_references")]
pub struct PeriodCloseReferences;
#[derive(WorthPolicy)]
#[worth(name = "fund.close_policy", gates(PeriodCloseReferences))]
pub struct ClosePolicy;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "fund.risk_refusal", structural)]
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

#[worth_query_decl::entity(name = "fund.book", disclosed_with = DeskAccount)]
pub struct Book {
    pub desk: EntityRef<DeskAccount>,
    pub limit_cents: i64,
    pub watch: SpatialBox<2>,
}

#[derive(WorthReduction)]
#[worth(name = "fund.nav", on = PositionLot, by = owner, leaf(VALUE_CENTS), summary = ExactSum<i64>)]
pub struct DeskNav;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.exposure_totals", structural)]
pub struct Exposure {
    pub net_cents: i64,
    pub bucket_gross_cents: i128,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.within_limits", structural)]
pub struct WithinLimits(pub i64);
#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "fund.limit_breach", structural)]
pub enum LimitBreach {
    #[worth(say = "gross exposure over limit")]
    Over,
    #[worth(say = "exposure unavailable")]
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.hedge_op")]
#[repr(u8)]
pub enum HedgeOp {
    Book {
        buyer: EntityRef<DeskAccount>,
        desk: EntityRef<DeskAccount>,
        target_lot: NamedRef<LotNames>,
    } = 0,
    Retarget {
        hedge: EntityRef<Hedge>,
        target_lot: NamedRef<LotNames>,
    } = 1,
    Delete {
        hedge: EntityRef<Hedge>,
    } = 2,
}

#[worth_query_host::action(name = "fund.book_hedge", writes(Hedge))]
pub fn book_hedge(
    d: &mut Draft<'_, FundProgram, BookHedge>,
    op: HedgeOp,
) -> Result<Option<EntityRef<Hedge>>, Error> {
    match op {
        HedgeOp::Book {
            buyer,
            desk,
            target_lot,
        } => Ok(Some(
            d.insert(
                NewHedge {
                    buyer,
                    desk,
                    target_lot,
                }
                .build()?,
            )?,
        )),
        HedgeOp::Retarget { hedge, target_lot } => {
            d.set(hedge, Hedge::TARGET_LOT, target_lot)?;
            Ok(Some(hedge))
        }
        HedgeOp::Delete { hedge } => {
            d.delete(hedge)?;
            Ok(None)
        }
    }
}

#[worth_query_decl::listing(name = "fund.positions", from = PositionLot, public, order_by(number))]
pub struct Positions;

mod producers;
pub use producers::{
    BookExposure, CollateralRequired, MarginCallActive, RiskLimitCheck, TradeSettle,
};

mod trades;
pub use trades::{
    cancel_trade, precede, rebook, reinstate_trade, CancelledTrade, TradeOp, TradeOrder,
};

pub(crate) fn risk_stop(
    stop: worth_query_host::ReadStop,
) -> worth_query_host::Demanded<RiskRefusal> {
    use worth_query_host::{Demanded, ReadStop};
    match stop {
        ReadStop::Host(error) => Demanded::Host(error),
        ReadStop::Missing(_) | ReadStop::Withheld(_) => Demanded::Refused(RiskRefusal::Missing),
    }
}
