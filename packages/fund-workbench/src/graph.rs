//! A fund directory contains aggregate and leaf desks. An allocation reached
//! through both subfunds contributes twice to the parent's gross allocation.
use crate::{
    convert_fx, Cents, Currency, Desk, DeskAccount, DeskNav, Fund, FundProgram, FxMicros, FxRate,
    LotKey, Money, RiskRefusal, Trade, TradeOrder,
};
use worth_query_decl::*;
use worth_query_host::Demanded::{self, Refused};
use worth_query_host::{
    Accepted, DisplayFrame, DisplayProducer, DisplayQuestion, Error, JobEnd, JobStanding,
    LiveDisplay, Run, Session, SnapshotRead, WorkspaceGesture,
};
use worth_query_open::HomeBuilder;
use worth_query_ops::OpsPreviewExt;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "fund.owns", from = Desk, to = Desk, acyclic)]
pub struct Owns;
#[derive(WorthFold)]
#[worth(
    name = "fund.look_through",
    along = Owns,
    node(Desk::ALPHA_CENTS),
    summary = ExactSum<i64>,
    withheld_targets = "a partial allocation cannot be priced"
)]
pub struct LookThroughExposure;
impl FoldLaw for LookThroughExposure {
    fn node(n: LookThroughExposureNode) -> ExactSum<i64> {
        ExactSum::of(n.alpha_cents)
    }
}

#[derive(WorthEntity)]
#[worth(name = "fund.clearinghouse", disclosed_with = Fund)]
pub struct Clearinghouse {
    pub fund: EntityRef<Fund>,
    pub name: Label<64>,
    pub grounded: bool,
}
#[derive(WorthEntity)]
#[worth(name = "fund.collateral_link", disclosed_with = Fund)]
pub struct CollateralLink {
    pub fund: EntityRef<Fund>,
    #[worth(link = PostingParty)]
    pub posted: EntityRef<Clearinghouse>,
    #[worth(link = ReceivingParty)]
    pub received: EntityRef<Clearinghouse>,
    pub active: bool,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(
    name = "fund.posting",
    from = CollateralLink,
    to = Clearinghouse,
    max_out = 1,
    on_delete = block
)]
pub struct PostingParty;
#[derive(worth_query_decl::WorthRelation)]
#[worth(
    name = "fund.receiving",
    from = CollateralLink,
    to = Clearinghouse,
    max_out = 1,
    on_delete = block
)]
pub struct ReceivingParty;
#[derive(WorthComponents)]
#[worth(
    name = "fund.netting",
    of = Clearinghouse,
    prescribed = Clearinghouse::GROUNDED,
    joined_by(CollateralLink(CollateralLink::POSTED, CollateralLink::RECEIVED, CollateralLink::ACTIVE))
)]
pub struct NettingCluster;
#[derive(WorthProducer)]
#[worth(
    name = "fund.counterparties",
    subject = NettingCluster,
    output = u64,
    refusal = RiskRefusal
)]
pub struct Counterparties;
#[derive(WorthAction)]
#[worth(
    name = "fund.net",
    writes(Clearinghouse, CollateralLink, PostingParty, ReceivingParty)
)]
pub struct Net {}

#[derive(WorthEntity)]
#[worth(name = "fund.fx_swap", disclosed_with = DeskAccount)]
pub struct FxSwap {
    pub desk: EntityRef<DeskAccount>,
    pub number: u64,
    pub pay_cents: i64,
    pub receive_cents: i64,
}
#[derive(WorthEntity)]
#[worth(
    name = "fund.swap_leg",
    disclosed_with = DeskAccount,
    via = desk,
    emitted_key = LotKey
)]
pub struct SwapLeg {
    pub desk: EntityRef<DeskAccount>,
    pub cents: i64,
    #[worth(link = Receivable)]
    pub counter: EntityRef<ReceiveLeg>,
}
#[derive(WorthEntity)]
#[worth(
    name = "fund.receive_leg",
    disclosed_with = DeskAccount,
    via = desk,
    emitted_key = LotKey
)]
pub struct ReceiveLeg {
    pub desk: EntityRef<DeskAccount>,
    pub cents: i64,
    #[worth(link = Payable)]
    pub counter: EntityRef<SwapLeg>,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(
    name = "fund.payable",
    from = ReceiveLeg,
    to = SwapLeg,
    max_out = 1,
    on_delete = block
)]
pub struct Payable;
#[derive(worth_query_decl::WorthRelation)]
#[worth(
    name = "fund.receivable",
    from = SwapLeg,
    to = ReceiveLeg,
    max_out = 1,
    on_delete = block
)]
pub struct Receivable;
#[derive(WorthProducer)]
#[worth(
    name = "fund.pay",
    subject = FxSwap,
    output = i64,
    reads(FxSwap::{NUMBER, PAY_CENTS}),
    emits(SwapLeg),
    targets(ReceiveLeg)
)]
pub struct PayLeg;
#[derive(WorthProducer)]
#[worth(
    name = "fund.receive",
    subject = FxSwap,
    output = i64,
    reads(FxSwap::{NUMBER, RECEIVE_CENTS}),
    emits(ReceiveLeg),
    targets(SwapLeg)
)]
pub struct Receive;
#[derive(WorthAction)]
#[worth(name = "fund.swap", writes(FxSwap))]
pub struct Swap {}
#[derive(WorthQuery)]
#[worth(name = "fund.payments", from = SwapLeg, public, order_by(cents))]
pub struct Payments;

#[derive(WorthEntity)]
#[worth(name = "fund.dealer_quote", disclosed_with = DeskAccount)]
pub struct DealerQuote {
    pub desk: EntityRef<DeskAccount>,
    /// Base currency of the desk (EUR, GBP, CHF, JPY or USD).
    /// Rates quote USD per major unit. A yen desk must net to whole yen.
    pub currency: Label<64>,
    pub fx_micros: i64,
    #[worth(sensitive)]
    pub spread: i64,
    #[worth(valid_until)]
    pub expires_at: Timestamp,
}
#[derive(WorthEntity)]
#[worth(name = "fund.portfolio")]
pub struct Portfolio {
    #[worth(link = RootAllocation)]
    pub root: EntityRef<Desk>,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(
    name = "fund.root_allocation",
    from = Portfolio,
    to = Desk,
    max_out = 1,
    on_delete = block
)]
pub struct RootAllocation;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "fund.prices", from = Portfolio, to = DealerQuote, cross_context)]
pub struct Prices;
#[derive(WorthAction)]
#[worth(
    name = "fund.allocate",
    writes(Owns, DealerQuote, Prices, Portfolio, RootAllocation)
)]
pub struct Allocate {}

/// A mark can only be displayed while all contributing quotes are live.
/// WORTH schedules the wake from the recipe reads, even on a memo hit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.marked_nav", structural)]
pub struct MarkedNav {
    pub cents: i64,
    pub expires_at: Timestamp,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(
    name = "fund.fx_band",
    question = EntityRef<DealerQuote>,
    output = i64,
    reads(DealerQuote::{DESK, CURRENCY, FX_MICROS}),
    labels(DealerQuote::CURRENCY),
    reductions(DeskNav),
    refusal = RiskRefusal
)]
pub struct FxBandQuestion;
#[derive(worth_query_decl::WorthRecipe)]
#[worth(
    name = "fund.mark",
    question = EntityRef<DealerQuote>,
    output = MarkedNav,
    reads(DealerQuote::EXPIRES_AT),
    labels(DealerQuote::CURRENCY),
    uses(FxBandQuestion),
    refusal = RiskRefusal
)]
pub struct DeskMarkToMarketQuestion;
#[derive(worth_query_decl::WorthRecipe)]
#[worth(
    name = "fund.readiness",
    question = EntityRef<Portfolio>,
    output = MarkedNav,
    reads(Portfolio::ROOT, DealerQuote::DESK),
    labels(DealerQuote::CURRENCY),
    outgoing(Prices),
    uses(DeskMarkToMarketQuestion),
    folds(LookThroughExposure),
    refusal = RiskRefusal
)]
pub struct FundReadinessQuestion;
impl DisplayProducer for FundReadinessQuestion {
    type Program = FundProgram;
    type Subject = Portfolio;
    type Answer = MarkedNav;
}

fn amount(sum: Reduced<ExactSum<i64>>) -> Result<i128, Demanded<RiskRefusal>> {
    match sum {
        Reduced::Complete(total) => total
            .total()
            .map(|(_, x)| x)
            .ok_or(Refused(RiskRefusal::Overflow)),
        Reduced::Undisclosed => Err(Refused(RiskRefusal::Missing)),
    }
}
fn accepted<T>(a: Answer<T, RiskRefusal>) -> Result<T, Demanded<RiskRefusal>> {
    match a {
        Answer::Answered(v) => Ok(v),
        Answer::Declined(r) => Err(Refused(r)),
    }
}

fn desk_mark(hundredths: i128, base: &str, micros: i64) -> Result<i64, RiskRefusal> {
    let currency = match base {
        "EUR" => Currency::Eur,
        "GBP" => Currency::Gbp,
        "CHF" => Currency::Chf,
        "JPY" => Currency::Jpy,
        "USD" => Currency::Usd,
        _ => return Err(RiskRefusal::Invalid),
    };
    // The ledger always stores hundredths. Money takes whole yen.
    // Refuse fractional yen instead of silently rounding the principal.
    let scale = 10_i128.pow(2 - currency.minor_digits());
    if hundredths % scale != 0 {
        return Err(RiskRefusal::Invalid);
    }
    let amount = Cents(i64::try_from(hundredths / scale).map_err(|_| RiskRefusal::Overflow)?);
    let rate = FxMicros::new(micros)
        .and_then(|rate| FxRate::new(currency, Currency::Usd, rate))
        .map_err(|_| RiskRefusal::Invalid)?;
    let converted =
        convert_fx(Money { amount, currency }, rate).map_err(|_| RiskRefusal::Overflow)?;
    Ok(converted.amount.0)
}

pub(crate) fn install(builder: HomeBuilder<FundProgram>) -> HomeBuilder<FundProgram> {
    builder
        .bind_producer::<Counterparties>(|r, c| {
            Ok(u64::try_from(r.members(&c)?.len()).map_err(|_| RiskRefusal::Overflow)?)
        })
        .bind_row_producer::<PayLeg>(|r, t, rows| {
            let key = LotKey(r.read_field(t, FxSwap::NUMBER)?);
            let cents = r.read_field(t, FxSwap::PAY_CENTS)?;
            let counter = rows.target::<ReceiveLeg>(key)?.into();
            rows.put(key, NewSwapLeg { cents, counter })?;
            Ok(cents)
        })
        .bind_row_producer::<Receive>(|r, t, rows| {
            let key = LotKey(r.read_field(t, FxSwap::NUMBER)?);
            let cents = r.read_field(t, FxSwap::RECEIVE_CENTS)?;
            let counter = rows.target::<SwapLeg>(key)?.into();
            rows.put(key, NewReceiveLeg { cents, counter })?;
            Ok(cents)
        })
        .bind_recipe::<Blotter>(|r, t| {
            r.output::<crate::TradeSettle>(*t)?
                .ok_or(Refused(RiskRefusal::Missing))
        })
        .bind_recipe::<FxBandQuestion>(|r, q| {
            let fx = r
                .field(*q, DealerQuote::FX_MICROS)?
                .present()
                .ok_or(Refused(RiskRefusal::Missing))?;
            let desk = r
                .field(*q, DealerQuote::DESK)?
                .present()
                .ok_or(Refused(RiskRefusal::Missing))?;
            let base = r
                .field(*q, DealerQuote::CURRENCY)?
                .present()
                .ok_or(Refused(RiskRefusal::Missing))?;
            let nav = amount(r.reduction::<DeskNav>(&GroupRef::new(desk, (desk,)))?)?;
            // The band consists of all rates yielding the same USD cent.
            // Convert the exact aggregate once, before the memo cutoff.
            desk_mark(nav, base.as_str(), fx).map_err(Refused)
        })
        .bind_recipe::<DeskMarkToMarketQuestion>(|r, q| {
            Ok(MarkedNav {
                cents: accepted(r.ask::<FxBandQuestion>(q)?)?,
                expires_at: r
                    .field(*q, DealerQuote::EXPIRES_AT)?
                    .present()
                    .ok_or(Refused(RiskRefusal::Missing))?,
            })
        })
        .bind_recipe::<FundReadinessQuestion>(|r, root| {
            let node = r
                .field(*root, Portfolio::ROOT)?
                .present()
                .ok_or(Refused(RiskRefusal::Missing))?;
            let mut total = amount(r.fold::<LookThroughExposure>(node)?)?;
            let quotes = r.neighbor_ids::<Prices>(*root, 4096)?;
            let mut expiry = None;
            for reply in r.ask_each::<DeskMarkToMarketQuestion>(&quotes)? {
                let mark = accepted(reply)?;
                expiry = Some(mark.expires_at.min(expiry.unwrap_or(mark.expires_at)));
                total = total
                    .checked_add(i128::from(mark.cents))
                    .ok_or(Refused(RiskRefusal::Overflow))?;
            }
            Ok(MarkedNav {
                cents: i64::try_from(total).map_err(|_| Refused(RiskRefusal::Overflow))?,
                expires_at: expiry.ok_or(Refused(RiskRefusal::Missing))?,
            })
        })
}

mod trades;
pub use trades::{preview_trade, stage_trade, Blotter, ReadinessDisplay};
