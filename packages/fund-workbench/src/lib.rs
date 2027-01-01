//! A fund's risk desk. Money is exact: amounts are integer minor units and
//! every conversion rounds once, half to even. Risk is a deterministic
//! Monte Carlo: the same question gives the same bits on every machine, and
//! [`verify_var_result`] checks an answer against its question under the
//! caller's meter without running the simulation again.
//!
//! ```
//! use fund_workbench::{
//!     simulate_var, verify_var_result, CovarianceMatrix, ExposureVector, MathError, VarInput,
//!     VarSpec,
//! };
//! // Two factors at 20% and 10% annual volatility, correlated at 0.5.
//! let covariance = CovarianceMatrix::from_correlation(
//!     &[0.20, 0.10],
//!     &[vec![1.0, 0.5], vec![0.5, 1.0]],
//! )?;
//! // $1m long the first factor, $500k short the second.
//! let book = ExposureVector {
//!     delta_cents: vec![100_000_000, -50_000_000],
//!     gamma_cents: vec![0, 0],
//! };
//! let input = VarInput::new(VarSpec {
//!     covariance,
//!     exposures: vec![book],
//!     paths: 2_000,
//!     horizon_days: 10,
//!     seed: 7,
//!     bucket_count: 100,
//! })?;
//! let answer = simulate_var(&input)?;
//! assert!(answer.summary.es_99_cents >= answer.summary.var_99_cents);
//!
//! // The meter is the caller's: here, a budget of one unit per factor and slice.
//! let mut left = 102_u64;
//! let mut charge = |units: u64| {
//!     left = left.checked_sub(units).ok_or("over budget")?;
//!     Ok::<(), &str>(())
//! };
//! assert!(verify_var_result(&input, &answer.summary, &answer.slices, &mut charge).is_ok());
//! # Ok::<(), MathError>(())
//! ```
#![forbid(unsafe_code)]

mod close;
mod graph;
mod landing;
mod math;
mod program;
mod settlement;
mod var;
mod worker;

pub use math::{
    compute_monte_carlo_var, convert_fx, mark_to_market, simulate_var, verify_var_result,
    AdmissionError, Bps, Cents, CovarianceMatrix, Currency, ExposureVector, FactorSensitivity,
    FxMicros, FxRate, Lots, MathError, Money, VarInput, VarResult, VarScenarioSlice, VarSpec,
    VarSummary, MAX_BUCKETS, MAX_FACTORS, MAX_PATHS,
};

pub use close::{
    begin_period, close_period, request_signoff, sign, AccountingPeriod, BeginPeriod,
    CloseAccountingPeriod, CloseCaseOf, NewAccountingPeriod, NewPeriodNote, PeriodNote,
    PeriodState, RecordRiskSignoff, RenamePeriod, RequestSignoff, RiskSignoff, SignoffBasis,
    SignoffQuestion, TWO_OFFICERS,
};
pub use graph::{
    preview_trade, stage_trade, Blotter, BuildRing, Clearinghouse, CollateralLink, Counterparties,
    CurrencyCode, DealerQuote, DeskMarkToMarketQuestion, FundReadinessQuestion, FxBandQuestion,
    FxSwap, LookThroughExposure, MarkedNav, NettingCluster, NewClearinghouse, NewCollateralLink,
    NewDealerQuote, NewFxSwap, NewPortfolio, Owns, PayLeg, Payments, Portfolio, Prices,
    ReadinessDisplay, Receive, ReceiveLeg, Replace, SwapLeg,
};
pub use landing::{land_var, review_var};
pub use program::{install, FundProgram};
pub use settlement::{
    cancel_trade, precede, rebook, reinstate_trade, Allocation, Book, BookExposure, CancelledTrade,
    CashLedger, CollateralRequired, Desk, DeskAccount, DeskKind, DeskNav, Exposure, Fill, Fund,
    Hedge, LimitBreach, LimitedPartner, LotKey, LotNames, LotRole, MarginCallActive, Membership,
    NewBook, NewDesk, NewDeskAccount, NewFund, NewHedge, NewLimitedPartner, NewTrade,
    PeriodCloseReferences, PositionLot, Positions, Precedes, Rebook, RiskBuckets, RiskLimitCheck,
    RiskRefusal, SettlementDep, ShortProbe, Trade, TradeSettle, WithinLimits,
};
pub use var::{
    request_var, Calibrate, Calibration, ComputeIntradayVarJob, ComputeVarJob, Mandate, RequestVar,
    Scenario, VarAuthority, VarMode, VarQuestion, VarRun, VarScenarioSliceRow,
    MAX_BLOB_CHUNK_BYTES, STAGING,
};
pub use worker::{serve_var, Assignment};
