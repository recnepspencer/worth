use crate::close::*;
use crate::graph::*;
use crate::settlement::*;
use crate::var::*;
use worth_jobs::{JobDispatch, JobRun};
use worth_query_decl::*;
use worth_query_open::{Footprint, HomeBuilder};

#[derive(WorthAction)]
#[worth(
    name = "fund.open",
    writes(Fund, LimitedPartner, Desk, DeskAccount, Book)
)]
pub struct OpenFund;

worth_program! {
    pub struct FundProgram;
    name: "fund.workbench",
    declare: [
        // Entities (inline FKs, inline indexes, and inline topological ranks auto-collected!)
        Fund, LimitedPartner, Desk, DeskAccount, Book, Trade, PositionLot, CashLedger, Hedge,
        Clearinghouse, CollateralLink, FxSwap, SwapLeg, ReceiveLeg, DealerQuote,
        Portfolio, Scenario, VarRun, VarScenarioSliceRow, AccountingPeriod, PeriodNote, RiskSignoff,
        // Explicit non-FK graph relations & reachability
        Membership, Precedes, Owns, Prices, SettlementDep, ShortProbe,
        // Derived reductions, folds, settled producers, recipes & admission checks (auto-installed!)
        LookThroughExposure, DeskNav,
        TradeSettle, BookExposure, RiskLimitCheck, MarginCallActive, CollateralRequired,
        Counterparties, PayLeg, Receive,
        FxBandQuestion, DeskMarkToMarketQuestion, FundReadinessQuestion, Blotter,
        VarQuestion, AdmitVarRun, SignoffQuestion, AdmitRiskSignoff,
        // Actions, records, effects, queries, naming & branch policy
        OpenFund, TradeOrder, BookHedge, Net, Allocate, Swap, Calibrate, RequestVar,
        BeginPeriod, AnnotatePeriod, RenamePeriod, RequestSignoff, RecordRiskSignoff,
        CloseAccountingPeriod,
        JobRun, JobDispatch<ComputeVarJob>, JobDispatch<ComputeIntradayVarJob>,
        Positions, Payments, LotNames, ClosePolicy,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Only ranked footprint closures remain on the builder; all pure producers,
/// recipes, approval cases and answer checks auto-install on `Home::open()`.
pub fn install(builder: HomeBuilder<FundProgram>) -> HomeBuilder<FundProgram> {
    builder.bind_footprint(Trade::RANK, 1, |rank| Footprint::Keys(vec![rank]))
}
