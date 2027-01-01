use crate::close::*;
use crate::graph::*;
use crate::settlement::*;
use crate::var::*;
use worth_jobs::{JobDispatch, JobDispatcher, JobRun};
use worth_query_decl::*;

use worth_query_open::{Footprint, HomeBuilder};

#[worth_query_decl::part(
    entities(
        Fund,
        LimitedPartner,
        Desk,
        DeskAccount,
        Book,
        Trade,
        PositionLot,
        CashLedger,
        Hedge,
        Clearinghouse,
        CollateralLink,
        FxSwap,
        SwapLeg,
        ReceiveLeg,
        DealerQuote,
        Portfolio,
        Scenario,
        VarRun,
        VarScenarioSliceRow,
        AccountingPeriod,
        PeriodNote,
        RiskSignoff
    ),
    relations(Precedes, Owns, Prices),
    reaches(SettlementDep, ShortProbe),
    folds(LookThroughExposure),
    reductions(DeskNav),
    producers(
        TradeSettle,
        BookExposure,
        RiskLimitCheck,
        MarginCallActive,
        CollateralRequired,
        Counterparties,
        PayLeg,
        Receive
    ),
    questions(
        CloseCaseOf,
        PeriodFx,
        FxBandQuestion,
        DeskMarkToMarketQuestion,
        FundReadinessQuestion,
        FundReadiness,
        Blotter,
        VarQuestion,
        AdmitVarRun,
        SignoffQuestion,
        AdmitRiskSignoff
    ),
    actions(
        Rebook,
        BuildRing,
        Replace,
        Calibrate,
        RequestVar,
        BeginPeriod,
        RenamePeriod,
        RequestSignoff,
        RecordRiskSignoff,
        CloseAccountingPeriod
    ),
    queries(Positions, Payments)
)]
impl Markets {}

worth_program! {
    pub struct FundProgram;
    name:"fund.workbench",
    resources:[JobDispatcher<FundProgram>],
    parts:[Markets],
    records:[JobRun],
    effects:[JobDispatch<ComputeVarJob>,JobDispatch<ComputeIntradayVarJob>],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Provides `JobDispatcher<FundProgram>` and binds ranked footprint; all pure
/// producers, recipes, approval cases, answer checks and actions auto-install
/// on `Home::open()`.
pub fn install(builder: HomeBuilder<FundProgram>) -> HomeBuilder<FundProgram> {
    builder
        .provide_from(JobDispatcher::open)
        .bind_footprint(Trade::RANK, 1, |rank| Footprint::Keys(vec![rank]))
}
