use crate::close::*;
use crate::graph::*;
use crate::settlement::*;
use crate::var::*;
use worth_jobs::{JobDispatch, JobDispatcher, JobRun};
use worth_query_decl::*;
use worth_query_host::{Draft, Error};
use worth_query_open::{Footprint, HomeBuilder};

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.open_op")]
#[repr(u8)]
pub enum OpenFundOp {
    CreateFund {
        name: Label<64>,
    } = 0,
    AddLp {
        fund: EntityRef<Fund>,
        management_fee_bps: u32,
    } = 1,
    AddDesk {
        kind: DeskKind,
        fund: EntityRef<Fund>,
        name: Label<64>,
        alpha_cents: i64,
    } = 2,
    SetDeskAlpha {
        desk: EntityRef<Desk>,
        alpha_cents: i64,
    } = 3,
    CreateDeskAccount {
        desk: EntityRef<Desk>,
    } = 4,
    CreateBook {
        desk: EntityRef<DeskAccount>,
        limit_cents: i64,
        watch: SpatialBox<2>,
    } = 5,
    SetBookLimit {
        book: EntityRef<Book>,
        limit_cents: i64,
    } = 6,
    SetBookWatch {
        book: EntityRef<Book>,
        watch: SpatialBox<2>,
    } = 7,
    DeleteBook {
        book: EntityRef<Book>,
    } = 8,
    DeleteDeskAccount {
        account: EntityRef<DeskAccount>,
    } = 9,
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

#[worth_query_host::action(
    name = "fund.open",
    writes(Fund, LimitedPartner, Desk, DeskAccount, Book)
)]
pub fn open_fund(
    d: &mut Draft<'_, FundProgram, OpenFund>,
    ops: BoundedVec<OpenFundOp, 32>,
) -> Result<worth_query_decl::BoundedVec<Created, 32>, Error> {
    let mut created = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            OpenFundOp::CreateFund { name } => {
                created.push(d.insert(Fund { name })?.id());
            }
            OpenFundOp::AddLp {
                fund,
                management_fee_bps,
            } => {
                created.push(
                    d.insert(LimitedPartner {
                        fund,
                        management_fee_bps,
                    })?
                    .id(),
                );
            }
            OpenFundOp::AddDesk {
                kind,
                fund,
                name,
                alpha_cents,
            } => {
                created.push(
                    d.insert(Desk {
                        kind,
                        fund,
                        name,
                        alpha_cents,
                    })?
                    .id(),
                );
            }
            OpenFundOp::SetDeskAlpha { desk, alpha_cents } => {
                d.set(desk, Desk::ALPHA_CENTS, alpha_cents)?;
            }
            OpenFundOp::CreateDeskAccount { desk } => {
                created.push(d.insert(DeskAccount { desk })?.id());
            }
            OpenFundOp::CreateBook {
                desk,
                limit_cents,
                watch,
            } => {
                created.push(
                    d.insert(Book {
                        desk,
                        limit_cents,
                        watch,
                    })?
                    .id(),
                );
            }
            OpenFundOp::SetBookLimit { book, limit_cents } => {
                d.set(book, Book::LIMIT_CENTS, limit_cents)?;
            }
            OpenFundOp::SetBookWatch { book, watch } => {
                d.set(book, Book::WATCH, watch)?;
            }
            OpenFundOp::DeleteBook { book } => {
                d.delete(book)?;
            }
            OpenFundOp::DeleteDeskAccount { account } => {
                d.delete(account)?;
            }
        }
    }
    Ok(worth_query_decl::BoundedVec::new(
        created.into_iter().map(Created::row).collect(),
    )?)
}

worth_program! {
    pub struct FundProgram;
    name: "fund.workbench",
    resources: [JobDispatcher<FundProgram>],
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

/// Provides `JobDispatcher<FundProgram>` and binds ranked footprint; all pure
/// producers, recipes, approval cases, answer checks and actions auto-install
/// on `Home::open()`.
pub fn install(builder: HomeBuilder<FundProgram>) -> HomeBuilder<FundProgram> {
    builder
        .provide_from(JobDispatcher::open)
        .bind_footprint(Trade::RANK, 1, |rank| Footprint::Keys(vec![rank]))
}
