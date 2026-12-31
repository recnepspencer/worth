use crate::close::*;
use crate::graph::*;
use crate::settlement::*;
use crate::var::*;
use worth_jobs::{JobDispatch, JobRun};
use worth_query_decl::*;
use worth_query_host::HomeBuilder;

#[derive(WorthAction)]
#[worth(
    action = "fund.open",
    writes(Fund, LimitedPartner, Desk, DeskAccount, AccountDesk, Book)
)]
pub struct OpenFund {}

worth_program! {
    pub struct FundProgram;
    name: "fund.workbench",
    entities: [
        Fund, LimitedPartner, Desk, DeskAccount, Book, Trade, PositionLot, CashLedger, Hedge,
        Clearinghouse, CollateralLink, FxSwap, SwapLeg, ReceiveLeg, DealerQuote,
        Portfolio, Scenario, VarRun, VarScenarioSliceRow, AccountingPeriod, PeriodNote, RiskSignoff
    ],
    relations: [
        AccountDesk, Membership, Precedes, HedgesAt, Owns, PostingParty, ReceivingParty,
        Payable, Receivable, Prices, RootAllocation, ScenarioBook, PeriodQuote
    ],
    topological_ranks: [
        TopologicalRank::new(Trade::RANK, &Membership::RELATION, &[Precedes::RELATION])
    ],
    reaches: [SettlementDep, ShortProbe],
    indexes: [RiskBuckets],
    folds: [LookThroughExposure],
    reductions: [DeskNav],
    producers: [
        TradeSettle, BookExposure, RiskLimitCheck, MarginCallActive, CollateralRequired,
        Counterparties, PayLeg, Receive, FxBandQuestion, DeskMarkToMarketQuestion,
        FundReadinessQuestion, Blotter, VarQuestion, SignoffQuestion
    ],
    actions: [
        OpenFund, TradeOrder, BookHedge, Net, Allocate, Swap, Calibrate, RequestVar,
        BeginPeriod, AnnotatePeriod, RenamePeriod, RequestSignoff, RecordRiskSignoff, CloseAccountingPeriod
    ],
    records: [JobRun],
    effects: [JobDispatch<ComputeVarJob>, JobDispatch<ComputeIntradayVarJob>],
    queries: [Positions, Payments],
    naming: [LotNames],
    policies: [ClosePolicy],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Install settlement, valuation, answer admission and close on one Home.
pub fn install(builder: HomeBuilder<FundProgram>) -> HomeBuilder<FundProgram> {
    let builder = crate::settlement::install(builder);
    let builder = crate::graph::install(builder);
    let builder = crate::var::install(builder);
    crate::close::install(builder)
}
