//! A fund directory contains aggregate and leaf desks. An allocation reached
//! through both subfunds contributes twice to the parent's gross allocation.
use crate::{
    convert_fx, Cents, Currency, Desk, DeskAccount, DeskNav, Fund, FundProgram, FxMicros, FxRate,
    LotKey, Money, RiskRefusal, Trade, TradeOrder,
};
use worth_query_decl::*;
use worth_query_host::Demanded::{self, Refused};
use worth_query_host::{
    Accepted, DisplayFrame, DisplayProducer, DisplayQuestion, Error, HomeBuilder, JobEnd,
    JobStanding, LiveDisplay, Run, Session, WorkspaceGesture,
};

#[derive(WorthSchema)]
#[worth(relation = "fund.owns", from = Desk, to = Desk, acyclic)]
pub struct Owns;
#[derive(WorthFold)]
#[worth(
    fold = "fund.look_through",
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

#[derive(WorthSchema)]
#[worth(entity = "fund.clearinghouse", disclosed_with = Fund)]
pub struct Clearinghouse {
    pub fund: EntityRef<Fund>,
    pub name: Label<64>,
    pub grounded: bool,
}
#[derive(WorthSchema)]
#[worth(entity = "fund.collateral_link", disclosed_with = Fund)]
pub struct CollateralLink {
    pub fund: EntityRef<Fund>,
    #[worth(link = PostingParty)]
    pub posted: EntityRef<Clearinghouse>,
    #[worth(link = ReceivingParty)]
    pub received: EntityRef<Clearinghouse>,
    pub active: bool,
}
#[derive(WorthSchema)]
#[worth(
    relation = "fund.posting",
    from = CollateralLink,
    to = Clearinghouse,
    max_out = 1,
    on_delete = block
)]
pub struct PostingParty;
#[derive(WorthSchema)]
#[worth(
    relation = "fund.receiving",
    from = CollateralLink,
    to = Clearinghouse,
    max_out = 1,
    on_delete = block
)]
pub struct ReceivingParty;
#[derive(WorthComponents)]
#[worth(
    components = "fund.netting",
    of = Clearinghouse,
    prescribed = Clearinghouse::GROUNDED,
    joined_by(CollateralLink(CollateralLink::POSTED, CollateralLink::RECEIVED, CollateralLink::ACTIVE))
)]
pub struct NettingCluster;
#[derive(WorthProducer)]
#[worth(
    producer = "fund.counterparties",
    subject = NettingCluster,
    output = u64,
    refusal = RiskRefusal
)]
pub struct Counterparties;
#[derive(WorthAction)]
#[worth(
    action = "fund.net",
    writes(Clearinghouse, CollateralLink, PostingParty, ReceivingParty)
)]
pub struct Net {}

#[derive(WorthSchema)]
#[worth(entity = "fund.fx_swap", disclosed_with = DeskAccount)]
pub struct FxSwap {
    pub desk: EntityRef<DeskAccount>,
    pub number: u64,
    pub pay_cents: i64,
    pub receive_cents: i64,
}
#[derive(WorthSchema)]
#[worth(
    entity = "fund.swap_leg",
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
#[derive(WorthSchema)]
#[worth(
    entity = "fund.receive_leg",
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
#[derive(WorthSchema)]
#[worth(
    relation = "fund.payable",
    from = ReceiveLeg,
    to = SwapLeg,
    max_out = 1,
    on_delete = block
)]
pub struct Payable;
#[derive(WorthSchema)]
#[worth(
    relation = "fund.receivable",
    from = SwapLeg,
    to = ReceiveLeg,
    max_out = 1,
    on_delete = block
)]
pub struct Receivable;
#[derive(WorthProducer)]
#[worth(
    producer = "fund.pay",
    subject = FxSwap,
    output = i64,
    reads(FxSwap::{NUMBER, PAY_CENTS}),
    emits(SwapLeg),
    targets(ReceiveLeg)
)]
pub struct PayLeg;
#[derive(WorthProducer)]
#[worth(
    producer = "fund.receive",
    subject = FxSwap,
    output = i64,
    reads(FxSwap::{NUMBER, RECEIVE_CENTS}),
    emits(ReceiveLeg),
    targets(SwapLeg)
)]
pub struct Receive;
#[derive(WorthAction)]
#[worth(action = "fund.swap", writes(FxSwap))]
pub struct Swap {}
#[derive(WorthQuery)]
#[worth(query = "fund.payments", from = SwapLeg, public, order_by(cents))]
pub struct Payments;

#[derive(WorthSchema)]
#[worth(entity = "fund.dealer_quote", disclosed_with = DeskAccount)]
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
#[derive(WorthSchema)]
#[worth(entity = "fund.portfolio")]
pub struct Portfolio {
    #[worth(link = RootAllocation)]
    pub root: EntityRef<Desk>,
}
#[derive(WorthSchema)]
#[worth(
    relation = "fund.root_allocation",
    from = Portfolio,
    to = Desk,
    max_out = 1,
    on_delete = block
)]
pub struct RootAllocation;
#[derive(WorthSchema)]
#[worth(relation = "fund.prices", from = Portfolio, to = DealerQuote, cross_context)]
pub struct Prices;
#[derive(WorthAction)]
#[worth(
    action = "fund.allocate",
    writes(Owns, DealerQuote, Prices, Portfolio, RootAllocation)
)]
pub struct Allocate {}

/// A mark can only be displayed while all contributing quotes are live.
/// WORTH schedules the wake from the recipe reads, even on a memo hit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "fund.marked_nav", structural)]
pub struct MarkedNav {
    pub cents: i64,
    pub expires_at: Timestamp,
}

#[derive(WorthProducer)]
#[worth(
    producer = "fund.fx_band",
    evaluation = fresh,
    question = EntityRef<DealerQuote>,
    output = i64,
    reads(DealerQuote::{DESK, CURRENCY, FX_MICROS}),
    labels(DealerQuote::CURRENCY),
    reductions(DeskNav),
    refusal = RiskRefusal
)]
pub struct FxBandQuestion;
#[derive(WorthProducer)]
#[worth(
    producer = "fund.mark",
    evaluation = fresh,
    question = EntityRef<DealerQuote>,
    output = MarkedNav,
    reads(DealerQuote::EXPIRES_AT),
    labels(DealerQuote::CURRENCY),
    uses(FxBandQuestion),
    refusal = RiskRefusal
)]
pub struct DeskMarkToMarketQuestion;
#[derive(WorthProducer)]
#[worth(
    producer = "fund.readiness",
    evaluation = fresh,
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
        .produce::<Counterparties>(|r, c| {
            Ok(u64::try_from(r.members(&c)?.len()).map_err(|_| RiskRefusal::Overflow)?)
        })
        .produce_rows::<PayLeg>(|r, t, rows| {
            let key = LotKey(r.field(t, FxSwap::NUMBER)?);
            let cents = r.field(t, FxSwap::PAY_CENTS)?;
            let counter = rows.target::<ReceiveLeg>(key)?.into();
            rows.put(key, NewSwapLeg { cents, counter })?;
            Ok(cents)
        })
        .produce_rows::<Receive>(|r, t, rows| {
            let key = LotKey(r.field(t, FxSwap::NUMBER)?);
            let cents = r.field(t, FxSwap::RECEIVE_CENTS)?;
            let counter = rows.target::<SwapLeg>(key)?.into();
            rows.put(key, NewReceiveLeg { cents, counter })?;
            Ok(cents)
        })
        .recipe::<Blotter>(|r, t| {
            r.produced::<crate::TradeSettle, _>(*t)?
                .ok_or(Refused(RiskRefusal::Missing))
        })
        .recipe::<FxBandQuestion>(|r, q| {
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
            let nav = amount(r.reduced::<DeskNav>(&GroupRef::new(desk, (desk,)))?)?;
            // The band consists of all rates yielding the same USD cent.
            // Convert the exact aggregate once, before the memo cutoff.
            desk_mark(nav, base.as_str(), fx).map_err(Refused)
        })
        .recipe::<DeskMarkToMarketQuestion>(|r, q| {
            Ok(MarkedNav {
                cents: accepted(r.ask::<FxBandQuestion>(q)?)?,
                expires_at: r
                    .field(*q, DealerQuote::EXPIRES_AT)?
                    .present()
                    .ok_or(Refused(RiskRefusal::Missing))?,
            })
        })
        .recipe::<FundReadinessQuestion>(|r, root| {
            let node = r
                .field(*root, Portfolio::ROOT)?
                .present()
                .ok_or(Refused(RiskRefusal::Missing))?;
            let mut total = amount(r.folded::<LookThroughExposure>(node)?)?;
            let quotes = r.neighbors::<Prices>(*root, 4096)?;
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

#[derive(WorthProducer)]
#[worth(
    producer = "fund.blotter",
    evaluation = fresh,
    question = EntityRef<Trade>,
    output = i64,
    reads(Trade::VALUE_CENTS),
    memo(Trade::VALUE_CENTS),
    refusal = RiskRefusal
)]
pub struct Blotter;
pub fn preview_trade(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
    value: i64,
) -> Result<Answer<i64, RiskRefusal>, Error> {
    s.preview_act::<TradeOrder, _, _>(
        trade.id(),
        None,
        |d| d.set(trade, Trade::VALUE_CENTS, value),
        |(), preview| preview.with_job(|job| job.ask::<Blotter>(&trade)),
    )
}

pub fn stage_trade(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
    value: i64,
) -> Result<WorkspaceGesture<FundProgram>, Error> {
    let gesture = s.begin_gesture()?;
    gesture
        .act::<TradeOrder, _>(Run::Fresh, trade.id(), None, |d| {
            d.set(trade, Trade::VALUE_CENTS, value)
        })?
        .executed()?;
    Ok(gesture)
}

/// One portfolio per screen. Only a result bound to the accepted offer
/// can leave this object. Poll again after a superseded offer.
pub struct ReadinessDisplay {
    display: LiveDisplay<FundProgram>,
    question: DisplayQuestion<FundReadinessQuestion>,
    portfolio: EntityRef<Portfolio>,
}
impl ReadinessDisplay {
    pub fn new(s: &Session<FundProgram>, portfolio: EntityRef<Portfolio>) -> Result<Self, Error> {
        Ok(Self {
            display: s.live_display()?,
            question: DisplayQuestion::new(),
            portfolio,
        })
    }
    pub fn next_wake(&self) -> Result<Option<Timestamp>, Error> {
        self.display.next_wake()
    }
    pub fn poll(&mut self) -> Result<Option<i64>, Error> {
        match self.display.poll()? {
            DisplayFrame::Quiet | DisplayFrame::Pending { .. } => {}
            DisplayFrame::Withdrawn => self.question.withdraw(),
            DisplayFrame::Offered(offer) => {
                let mut prepared = None;
                self.question
                    .want(offer.shown(), self.portfolio, |ticket, value, _| {
                        prepared = Some((ticket, value));
                        Ok(())
                    })?;
                if let Some((ticket, value)) = prepared {
                    self.question.finish(ticket, JobEnd::Answered(value))?;
                }
                match self.display.accept(offer)? {
                    Accepted::Superseded => return Ok(None),
                    Accepted::Shown => {}
                    Accepted::Withdrawn => self.question.withdraw(),
                }
            }
        }
        let Some(shown) = self.display.shown() else {
            return Ok(None);
        };
        Ok(
            if let Some(JobStanding::Answered(value)) = self.question.standing(shown)? {
                (shown.as_of() < value.expires_at).then_some(value.cents)
            } else {
                None
            },
        )
    }
}
