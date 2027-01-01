//! A fund directory contains aggregate and leaf desks. An allocation reached
//! through both subfunds contributes twice to the parent's gross allocation.
use crate::settlement::risk_stop;
use crate::{
    convert_fx, Cents, Currency, Desk, DeskAccount, DeskNav, Fund, FundProgram, FxMicros, FxRate,
    LotKey, Money, RiskRefusal, Trade,
};
use worth_query_decl::*;
use worth_query_host::Demanded::{self, Refused};
use worth_query_host::{
    Accepted, ComponentRef, DisplayFrame, DisplayFrames, DisplayQuestion, Draft, Error, JobEnd,
    JobStanding, Reads, Session, Whole,
};
use worth_query_open::{ProducerReads, RowSet, Unproduced};
use worth_query_ops::OpsPreviewExt;

#[derive(WorthRelation)]
#[worth(name = "fund.owns",edits(link,unlink), from = Desk, to = Desk, acyclic)]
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

#[derive(WorthEntity)]
#[worth(name = "fund.clearinghouse",edits(insert,set(grounded)), in_class(Fund via fund))]
pub struct Clearinghouse {
    pub fund: EntityRef<Fund>,
    pub name: Label<64>,
    pub grounded: bool,
}
#[derive(WorthEntity)]
#[worth(name = "fund.collateral_link",edits(insert,delete,set(active)), in_class(Fund via fund))]
pub struct CollateralLink {
    pub fund: EntityRef<Fund>,
    #[worth(fk(name = "fund.posting", on_delete = block))]
    pub posted: EntityRef<Clearinghouse>,
    #[worth(fk(name = "fund.receiving", on_delete = block))]
    pub received: EntityRef<Clearinghouse>,
    pub active: bool,
}
#[derive(WorthComponents)]
#[worth(
    name = "fund.netting",
    of = Clearinghouse,
    prescribed = Clearinghouse::GROUNDED,
    joined_by(CollateralLink(CollateralLink::POSTED, CollateralLink::RECEIVED, CollateralLink::ACTIVE))
)]
pub struct NettingCluster;
#[worth_query_host::settle(name = "fund.counterparties")]
pub fn counterparties(
    r: &mut ProducerReads<'_, Counterparties>,
    c: ComponentRef<NettingCluster>,
) -> Result<u64, Unproduced<RiskRefusal>> {
    Ok(u64::try_from(r.members(&c)?.len()).map_err(|_| RiskRefusal::Overflow)?)
}

/// Identity of a row created by a heterogeneous batch.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="fund.created",version=1,life=owner)]
pub struct Created([u8; 16]);
impl Created {
    pub(crate) fn row(id: worth_query_decl::EntityId) -> Self {
        Self(id.to_le_bytes())
    }
    pub fn id(self) -> worth_query_decl::EntityId {
        worth_query_decl::EntityId::from_le_bytes(self.0)
    }
}

#[derive(WorthEntity)]
#[worth(name = "fund.fx_swap",edits(insert,delete,set(pay_cents,receive_cents)), in_class(DeskAccount via desk))]
pub struct FxSwap {
    pub desk: EntityRef<DeskAccount>,
    pub number: u64,
    pub pay_cents: i64,
    pub receive_cents: i64,
}
#[derive(WorthEntity)]
#[worth(name = "fund.swap_leg", disclosed_with = DeskAccount, via = desk, emitted_key = LotKey)]
pub struct SwapLeg {
    pub desk: EntityRef<DeskAccount>,
    pub cents: i64,
    #[worth(fk(name = "fund.receivable", on_delete = block))]
    pub counter: EntityRef<ReceiveLeg>,
}
#[derive(WorthEntity)]
#[worth(name = "fund.receive_leg", disclosed_with = DeskAccount, via = desk, emitted_key = LotKey)]
pub struct ReceiveLeg {
    pub desk: EntityRef<DeskAccount>,
    pub cents: i64,
    #[worth(fk(name = "fund.payable", on_delete = block))]
    pub counter: EntityRef<SwapLeg>,
}
#[worth_query_host::settle(
    name = "fund.pay",
    reads(FxSwap::{NUMBER, PAY_CENTS}),
    emits(SwapLeg),
    targets(ReceiveLeg)
)]
pub fn pay_leg(
    r: &mut ProducerReads<'_, PayLeg>,
    t: EntityRef<FxSwap>,
    rows: &mut RowSet<PayLeg>,
) -> Result<i64, Unproduced> {
    let key = LotKey(r.read_field(t, FxSwap::NUMBER)?);
    let cents = r.read_field(t, FxSwap::PAY_CENTS)?;
    let counter = rows.target::<ReceiveLeg>(key)?.into();
    rows.put(key, NewSwapLeg { cents, counter })?;
    Ok(cents)
}
#[worth_query_host::settle(
    name = "fund.receive",
    reads(FxSwap::{NUMBER, RECEIVE_CENTS}),
    emits(ReceiveLeg),
    targets(SwapLeg)
)]
pub fn receive(
    r: &mut ProducerReads<'_, Receive>,
    t: EntityRef<FxSwap>,
    rows: &mut RowSet<Receive>,
) -> Result<i64, Unproduced> {
    let key = LotKey(r.read_field(t, FxSwap::NUMBER)?);
    let cents = r.read_field(t, FxSwap::RECEIVE_CENTS)?;
    let counter = rows.target::<SwapLeg>(key)?.into();
    rows.put(key, NewReceiveLeg { cents, counter })?;
    Ok(cents)
}

#[worth_query_decl::listing(name = "fund.payments", from = SwapLeg, public, order_by(cents))]
pub struct Payments;

fn currency_code_rule(code: &str) -> Result<(), &'static str> {
    match code {
        "EUR" | "GBP" | "CHF" | "JPY" | "USD" => Ok(()),
        _ => Err("unsupported currency code; expected EUR, GBP, CHF, JPY or USD"),
    }
}

/// Validated three-letter ISO currency code for dealer quotes.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "fund.currency_code", max = 3, check = currency_code_rule)]
pub struct CurrencyCode(BoundedString<3>);

#[worth_query_decl::entity(name = "fund.dealer_quote",edits(insert,delete,set(currency,fx_micros,spread,expires_at)), in_class(DeskAccount via desk))]
pub struct DealerQuote {
    pub desk: EntityRef<DeskAccount>,
    /// Base currency of the desk (EUR, GBP, CHF, JPY or USD).
    /// Rates quote USD per major unit. A yen desk must net to whole yen.
    pub currency: CurrencyCode,
    pub fx_micros: i64,
    #[worth(sensitive)]
    pub spread: i64,
    #[worth(valid_until)]
    pub expires_at: Timestamp,
}
#[worth_query_decl::entity(name = "fund.portfolio", edits(insert))]
pub struct Portfolio {
    #[worth(fk(name = "fund.root_allocation", on_delete = block))]
    pub root: EntityRef<Desk>,
}
#[derive(WorthRelation)]
#[worth(name = "fund.prices",edits(link,unlink), from = Portfolio, to = DealerQuote, cross_context)]
pub struct Prices;

/// A mark can only be displayed while all contributing quotes are live.
/// WORTH schedules the wake from the recipe reads, even on a memo hit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.marked_nav", structural)]
pub struct MarkedNav {
    pub cents: i64,
    pub expires_at: Timestamp,
}

fn amount(sum: Whole<ExactSum<i64>>) -> Result<i128, Demanded<RiskRefusal>> {
    match sum {
        Whole::Known(total) => total
            .total()
            .map(|(_, x)| x)
            .ok_or(Refused(RiskRefusal::Overflow)),
        Whole::Undisclosed => Err(Refused(RiskRefusal::Missing)),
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

#[worth_query_host::question(name = "fund.fx_band", reductions(DeskNav))]
pub fn fx_band_question(
    r: &Reads<'_, FundProgram, FxBandQuestion>,
    q: &EntityRef<DealerQuote>,
) -> Result<i64, Demanded<RiskRefusal>> {
    let quote = r.at(*q);
    let fx = quote.fx_micros().map_err(risk_stop)?;
    let desk = quote.desk().map_err(risk_stop)?.reference();
    let base = quote.currency().map_err(risk_stop)?;
    let nav = amount(r.reduction::<DeskNav>(desk)?)?;
    desk_mark(nav, base.as_str(), fx).map_err(Refused)
}

#[worth_query_host::question(name = "fund.mark", uses(FxBandQuestion))]
pub fn desk_mark_to_market_question(
    r: &Reads<'_, FundProgram, DeskMarkToMarketQuestion>,
    q: &EntityRef<DealerQuote>,
) -> Result<MarkedNav, Demanded<RiskRefusal>> {
    Ok(MarkedNav {
        cents: accepted(r.ask::<FxBandQuestion>(q)?)?,
        expires_at: r.at(*q).expires_at().map_err(risk_stop)?,
    })
}

#[worth_query_host::question(
    name = "fund.readiness",
    outgoing(Prices),
    uses(DeskMarkToMarketQuestion),
    folds(LookThroughExposure)
)]
pub fn fund_readiness_question(
    r: &Reads<'_, FundProgram, FundReadinessQuestion>,
    root: &EntityRef<Portfolio>,
) -> Result<MarkedNav, Demanded<RiskRefusal>> {
    let node = r.at(*root).root().map_err(risk_stop)?.reference();
    let mut total = amount(r.fold::<LookThroughExposure>(node)?)?;
    let quotes = r.neighbor_ids::<Prices>(*root, 4096)?.complete()?;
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
}

mod trades;
pub use trades::{preview_trade, stage_trade, Blotter, ReadinessDisplay};

#[worth_query_decl::part()]
impl GraphActions {
    #[worth_query_host::action(name = "fund.build_ring", writes(Clearinghouse, CollateralLink))]
    pub fn build_ring(
        d: &mut Draft<'_, FundProgram, BuildRing>,
        fund: EntityRef<Fund>,
        count: u32,
    ) -> Result<BoundedVec<Created, 65536>, Error> {
        let mut created = Vec::new();
        let mut houses = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
        for i in 0..count {
            let name = Label::new(&format!("CH-{i}"))?;
            let ch = d.insert(Clearinghouse {
                fund,
                name,
                grounded: i == 0,
            })?;
            houses.push(ch);
        }
        for (i, &posted) in houses.iter().enumerate() {
            if let Some(&received) = houses.get((i + 1) % houses.len()) {
                let link = d.insert(CollateralLink {
                    fund,
                    posted,
                    received,
                    active: true,
                })?;
                created.push(link.id());
            }
        }
        for ch in houses {
            created.push(ch.id());
        }
        Ok(BoundedVec::new(
            created.into_iter().map(Created::row).collect(),
        )?)
    }

    #[worth_query_host::action(name = "fund.replace", writes(FxSwap))]
    pub fn replace(
        d: &mut Draft<'_, FundProgram, Replace>,
        old: EntityRef<FxSwap>,
        desk: EntityRef<DeskAccount>,
        number: u64,
        pay_cents: i64,
        receive_cents: i64,
    ) -> Result<EntityRef<FxSwap>, Error> {
        d.delete(old)?;
        d.insert(NewFxSwap {
            desk,
            number,
            pay_cents,
            receive_cents,
        })
    }
}
