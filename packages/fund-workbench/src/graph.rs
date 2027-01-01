//! A fund directory contains aggregate and leaf desks. An allocation reached
//! through both subfunds contributes twice to the parent's gross allocation.
use crate::{
    convert_fx, Cents, Currency, Desk, DeskAccount, DeskNav, Fund, FundProgram, FxMicros, FxRate,
    LotKey, Money, RiskRefusal, Trade, TradeOp, TradeOrder,
};
use worth_query_decl::*;
use worth_query_host::Demanded::{self, Refused};
use worth_query_host::{
    Accepted, ComponentRef, Confined, DisplayFrame, DisplayQuestion, Draft, Error, JobEnd,
    JobStanding, LiveDisplay, Reduced, Session, SnapshotRead, WorkspaceGesture,
};
use worth_query_open::{ProducerReads, RowSet, Unproduced};
use worth_query_ops::OpsPreviewExt;

#[derive(WorthRelation)]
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
#[worth_query_host::producer(name = "fund.counterparties")]
pub fn counterparties(
    r: &mut ProducerReads<'_, Counterparties>,
    c: ComponentRef<NettingCluster>,
) -> Result<u64, Unproduced<RiskRefusal>> {
    Ok(u64::try_from(r.members(&c)?.len()).map_err(|_| RiskRefusal::Overflow)?)
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.net_op")]
#[repr(u8)]
pub enum NetOp {
    AddClearinghouse {
        fund: EntityRef<Fund>,
        name: Label<64>,
        grounded: bool,
    } = 0,
    SetGrounded {
        clearinghouse: EntityRef<Clearinghouse>,
        grounded: bool,
    } = 1,
    AddLink {
        fund: EntityRef<Fund>,
        posted: EntityRef<Clearinghouse>,
        received: EntityRef<Clearinghouse>,
        active: bool,
    } = 2,
    SetLinkActive {
        link: EntityRef<CollateralLink>,
        active: bool,
    } = 3,
    DeleteLink {
        link: EntityRef<CollateralLink>,
    } = 4,
    BuildRing {
        fund: EntityRef<Fund>,
        count: u32,
    } = 5,
}

#[worth_query_host::action(name = "fund.net", writes(Clearinghouse, CollateralLink))]
pub fn net(
    d: &mut Draft<'_, FundProgram, Net>,
    ops: BoundedVec<NetOp, 32>,
) -> Result<worth_query_decl::BoundedVec<crate::program::Created, 65536>, Error> {
    let mut created = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            NetOp::AddClearinghouse {
                fund,
                name,
                grounded,
            } => {
                created.push(
                    d.insert(Clearinghouse {
                        fund,
                        name,
                        grounded,
                    })?
                    .id(),
                );
            }
            NetOp::SetGrounded {
                clearinghouse,
                grounded,
            } => {
                d.set(clearinghouse, Clearinghouse::GROUNDED, grounded)?;
            }
            NetOp::AddLink {
                fund,
                posted,
                received,
                active,
            } => {
                created.push(
                    d.insert(CollateralLink {
                        fund,
                        posted,
                        received,
                        active,
                    })?
                    .id(),
                );
            }
            NetOp::SetLinkActive { link, active } => {
                d.set(link, CollateralLink::ACTIVE, active)?;
            }
            NetOp::DeleteLink { link } => {
                d.delete(link)?;
            }
            NetOp::BuildRing { fund, count } => {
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
            }
        }
    }
    Ok(worth_query_decl::BoundedVec::new(
        created
            .into_iter()
            .map(crate::program::Created::row)
            .collect(),
    )?)
}

#[derive(WorthEntity)]
#[worth(name = "fund.fx_swap", disclosed_with = DeskAccount)]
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
#[worth_query_host::producer(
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
#[worth_query_host::producer(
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

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.swap_op")]
#[repr(u8)]
pub enum SwapOp {
    Create {
        desk: EntityRef<DeskAccount>,
        number: u64,
        pay_cents: i64,
        receive_cents: i64,
    } = 0,
    Update {
        swap: EntityRef<FxSwap>,
        pay_cents: i64,
        receive_cents: i64,
    } = 1,
    Delete {
        swap: EntityRef<FxSwap>,
    } = 2,
    Replace {
        old: EntityRef<FxSwap>,
        desk: EntityRef<DeskAccount>,
        number: u64,
        pay_cents: i64,
        receive_cents: i64,
    } = 3,
}

#[worth_query_host::action(name = "fund.swap", writes(FxSwap))]
pub fn swap(
    d: &mut Draft<'_, FundProgram, Swap>,
    op: SwapOp,
) -> Result<Option<EntityRef<FxSwap>>, Error> {
    match op {
        SwapOp::Create {
            desk,
            number,
            pay_cents,
            receive_cents,
        } => Ok(Some(d.insert(FxSwap {
            desk,
            number,
            pay_cents,
            receive_cents,
        })?)),
        SwapOp::Update {
            swap,
            pay_cents,
            receive_cents,
        } => {
            d.set(swap, FxSwap::PAY_CENTS, pay_cents)?;
            d.set(swap, FxSwap::RECEIVE_CENTS, receive_cents)?;
            Ok(Some(swap))
        }
        SwapOp::Delete { swap } => {
            d.delete(swap)?;
            Ok(None)
        }
        SwapOp::Replace {
            old,
            desk,
            number,
            pay_cents,
            receive_cents,
        } => {
            d.delete(old)?;
            Ok(Some(d.insert(FxSwap {
                desk,
                number,
                pay_cents,
                receive_cents,
            })?))
        }
    }
}

#[derive(WorthQuery)]
#[worth(name = "fund.payments", from = SwapLeg, public, order_by(cents))]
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

#[derive(WorthEntity)]
#[worth(name = "fund.dealer_quote", disclosed_with = DeskAccount)]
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
#[derive(WorthEntity)]
#[worth(name = "fund.portfolio")]
pub struct Portfolio {
    #[worth(fk(name = "fund.root_allocation", on_delete = block))]
    pub root: EntityRef<Desk>,
}
#[derive(WorthRelation)]
#[worth(name = "fund.prices", from = Portfolio, to = DealerQuote, cross_context)]
pub struct Prices;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.allocate_op")]
#[repr(u8)]
pub enum AllocateOp {
    LinkOwns {
        parent: EntityRef<Desk>,
        child: EntityRef<Desk>,
    } = 0,
    UnlinkOwns {
        parent: EntityRef<Desk>,
        child: EntityRef<Desk>,
    } = 1,
    AddQuote {
        desk: EntityRef<DeskAccount>,
        currency: CurrencyCode,
        fx_micros: i64,
        spread: i64,
        expires_at: Timestamp,
    } = 2,
    SetQuoteFx {
        quote: EntityRef<DealerQuote>,
        fx_micros: i64,
    } = 3,
    SetQuoteSpread {
        quote: EntityRef<DealerQuote>,
        spread: i64,
    } = 4,
    SetQuoteExpiry {
        quote: EntityRef<DealerQuote>,
        expires_at: Timestamp,
    } = 5,
    DeleteQuote {
        quote: EntityRef<DealerQuote>,
    } = 6,
    CreatePortfolio {
        root: EntityRef<Desk>,
    } = 7,
    LinkPrice {
        portfolio: EntityRef<Portfolio>,
        quote: EntityRef<DealerQuote>,
    } = 8,
    UnlinkPrice {
        portfolio: EntityRef<Portfolio>,
        quote: EntityRef<DealerQuote>,
    } = 9,
    SetQuoteCurrency {
        quote: EntityRef<DealerQuote>,
        currency: CurrencyCode,
    } = 10,
}

#[worth_query_host::action(name = "fund.allocate", writes(Owns, DealerQuote, Prices, Portfolio))]
pub fn allocate(
    d: &mut Draft<'_, FundProgram, Allocate>,
    ops: BoundedVec<AllocateOp, 32>,
) -> Result<worth_query_decl::BoundedVec<crate::program::Created, 65536>, Error> {
    let mut created = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            AllocateOp::LinkOwns { parent, child } => d.relate::<Owns>(parent, child)?,
            AllocateOp::UnlinkOwns { parent, child } => d.unrelate::<Owns>(parent, child)?,
            AllocateOp::AddQuote {
                desk,
                currency,
                fx_micros,
                spread,
                expires_at,
            } => {
                created.push(
                    d.insert(DealerQuote {
                        desk,
                        currency,
                        fx_micros,
                        spread,
                        expires_at,
                    })?
                    .id(),
                );
            }
            AllocateOp::SetQuoteFx { quote, fx_micros } => {
                d.set(quote, DealerQuote::FX_MICROS, fx_micros)?;
            }
            AllocateOp::SetQuoteCurrency { quote, currency } => {
                d.set(quote, DealerQuote::CURRENCY, currency)?;
            }
            AllocateOp::SetQuoteSpread { quote, spread } => {
                d.set(quote, DealerQuote::SPREAD, spread)?;
            }
            AllocateOp::SetQuoteExpiry { quote, expires_at } => {
                d.set(quote, DealerQuote::EXPIRES_AT, expires_at)?;
            }
            AllocateOp::DeleteQuote { quote } => {
                d.delete(quote)?;
            }
            AllocateOp::CreatePortfolio { root } => {
                created.push(d.insert(Portfolio { root })?.id());
            }
            AllocateOp::LinkPrice { portfolio, quote } => {
                d.relate::<Prices>(portfolio, quote)?;
            }
            AllocateOp::UnlinkPrice { portfolio, quote } => {
                d.unrelate::<Prices>(portfolio, quote)?;
            }
        }
    }
    Ok(worth_query_decl::BoundedVec::new(
        created
            .into_iter()
            .map(crate::program::Created::row)
            .collect(),
    )?)
}

/// A mark can only be displayed while all contributing quotes are live.
/// WORTH schedules the wake from the recipe reads, even on a memo hit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.marked_nav", structural)]
pub struct MarkedNav {
    pub cents: i64,
    pub expires_at: Timestamp,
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

#[worth_query_host::recipe(
    name = "fund.fx_band",
    reads(DealerQuote::{DESK, CURRENCY, FX_MICROS}),
    reductions(DeskNav)
)]
pub fn fx_band_question(
    r: &Confined<'_, FundProgram, FxBandQuestion>,
    q: &EntityRef<DealerQuote>,
) -> Result<i64, Demanded<RiskRefusal>> {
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
    let nav = amount(r.reduction::<DeskNav>(desk)?)?;
    desk_mark(nav, base.as_str(), fx).map_err(Refused)
}

#[worth_query_host::recipe(
    name = "fund.mark",
    reads(DealerQuote::EXPIRES_AT),
    uses(FxBandQuestion)
)]
pub fn desk_mark_to_market_question(
    r: &Confined<'_, FundProgram, DeskMarkToMarketQuestion>,
    q: &EntityRef<DealerQuote>,
) -> Result<MarkedNav, Demanded<RiskRefusal>> {
    Ok(MarkedNav {
        cents: accepted(r.ask::<FxBandQuestion>(q)?)?,
        expires_at: r
            .field(*q, DealerQuote::EXPIRES_AT)?
            .present()
            .ok_or(Refused(RiskRefusal::Missing))?,
    })
}

#[worth_query_host::recipe(
    name = "fund.readiness",
    reads(Portfolio::ROOT, DealerQuote::DESK),
    outgoing(Prices),
    uses(DeskMarkToMarketQuestion),
    folds(LookThroughExposure)
)]
pub fn fund_readiness_question(
    r: &Confined<'_, FundProgram, FundReadinessQuestion>,
    root: &EntityRef<Portfolio>,
) -> Result<MarkedNav, Demanded<RiskRefusal>> {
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
}

mod trades;
pub use trades::{preview_trade, stage_trade, Blotter, ReadinessDisplay};
