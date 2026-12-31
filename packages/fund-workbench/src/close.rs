//! The signatory confirms a specific run on a reviewed head. Two other
//! officers approve the latest close case. The transaction relies on both
//! durable answers and the quote through publication.
use crate::{
    Book, DealerQuote, FundProgram, PeriodCloseReferences, RiskLimitCheck, RiskRefusal, Scenario,
    VarRun,
};
use std::num::NonZeroU8;
use worth_query_decl::*;
use worth_query_host::{
    Acted, ActionPlan, ChargedBytes, Demanded::Refused, Error, ReviewedHead, Run, RunKey, Session,
    SnapshotRead,
};
use worth_query_open::{AnswerRejection, HomeBuilder};
use worth_query_ops::OpsDraftAdvancedExt;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.period_state")]
#[repr(u8)]
pub enum PeriodState {
    Open = 1,
    Closed = 2,
}

#[derive(WorthEntity)]
#[worth(name = "fund.period", frozen_when(STATE = PeriodState::Closed))]
pub struct AccountingPeriod {
    pub name: Label<64>,
    pub state: PeriodState,
    #[worth(weak_ref = "answer identity is validated by Draft::rely_on")]
    pub run: EntityRef<VarRun>,
    #[worth(link = PeriodQuote)]
    pub quote: EntityRef<DealerQuote>,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(
    name = "fund.period_quote",
    from = AccountingPeriod,
    to = DealerQuote,
    max_out = 1,
    on_delete = block
)]
pub struct PeriodQuote;
/// Closing notes are part of the period's frozen disclosure class.
#[derive(WorthEntity)]
#[worth(name = "fund.period_note", disclosed_with = AccountingPeriod)]
pub struct PeriodNote {
    pub period: EntityRef<AccountingPeriod>,
    pub text: Label<64>,
}
#[derive(WorthAction)]
#[worth(name = "fund.annotate", writes(PeriodNote))]
pub struct AnnotatePeriod {}

#[derive(WorthAction)]
#[worth(name = "fund.begin_period", writes(AccountingPeriod, PeriodQuote))]
pub struct BeginPeriod {}
#[derive(WorthAction)]
#[worth(name = "fund.rename", writes(AccountingPeriod::NAME))]
pub struct RenamePeriod {}

pub fn begin_period(
    s: &Session<FundProgram>,
    run: EntityRef<VarRun>,
    quote: EntityRef<DealerQuote>,
    name: Label<64>,
) -> Result<EntityRef<AccountingPeriod>, Error> {
    Ok(s.act(Run::fresh(run, BeginPeriod {}), |d, _| {
        d.rely_on(run)?;
        d.rely_on_valid(quote)?;
        d.insert(AccountingPeriod {
            name: name.clone(),
            state: PeriodState::Open,
            run,
            quote,
        })
    })?
    .executed()?
    .0)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.signoff_basis", structural)]
pub struct SignoffBasis {
    pub net_cents: i64,
    pub limit_cents: i64,
    pub fx_micros: i64,
    pub expires_at: Timestamp,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(
    name = "fund.signoff",
    question = EntityRef<AccountingPeriod>,
    output = SignoffBasis,
    refusal = RiskRefusal,
    reads(AccountingPeriod::{RUN, QUOTE}, DealerQuote::FX_MICROS, DealerQuote::EXPIRES_AT, VarRun::SCENARIO, Scenario::BOOK, Book::LIMIT_CENTS),
    memo(AccountingPeriod::RUN, AccountingPeriod::QUOTE, DealerQuote::FX_MICROS, DealerQuote::EXPIRES_AT, VarRun::SCENARIO, Scenario::BOOK, Book::LIMIT_CENTS)
)]
pub struct SignoffQuestion;
impl worth_query_host::DisplayProducer for SignoffQuestion {
    type Program = FundProgram;
    type Subject = AccountingPeriod;
    type Answer = SignoffBasis;
}
#[derive(WorthEntity)]
#[worth(name = "fund.risk_signoff", answers = SignoffQuestion)]
pub struct RiskSignoff {
    pub period: EntityRef<AccountingPeriod>,
    #[worth(evidence)]
    pub asked: EvidenceRef<SignoffQuestion>,
    #[worth(answer = person)]
    pub approved: Option<bool>,
}
#[derive(WorthAction)]
#[worth(name = "fund.request_signoff", writes(RiskSignoff))]
pub struct RequestSignoff {}
#[derive(WorthAction)]
#[worth(name = "fund.record_signoff", basis = reviewed, writes(RiskSignoff))]
pub struct RecordRiskSignoff {
    pub signoff: EntityRef<RiskSignoff>,
}

#[derive(WorthEntity)]
#[worth(name = "fund.close_case")]
pub struct CloseCase {
    pub state: PeriodState,
    #[worth(weak_ref = "immutable approval evidence names the supplied answer")]
    pub run: EntityRef<VarRun>,
    pub fx_micros: i64,
    #[worth(valid_until)]
    pub expiry: Timestamp,
}
#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(
    name = "fund.close_case_of",
    subject = AccountingPeriod, output = CloseCase,
    reads(AccountingPeriod::{RUN, STATE, QUOTE}, DealerQuote::{FX_MICROS, EXPIRES_AT})
)]
pub struct CloseCaseOf;
pub const TWO_OFFICERS: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::MIN.saturating_add(1),
    ability: Ability::Approve,
    distinct_from_authors: true,
};
#[derive(WorthAction)]
#[worth(
    name = "fund.close",
    writes(AccountingPeriod::STATE),
    quorum = TWO_OFFICERS,
    approves = CloseCaseOf
)]
pub struct CloseAccountingPeriod {
    pub signoff: EntityRef<RiskSignoff>,
}

fn blocked() -> Error {
    Error::invariant_violation(
        "fund.close",
        "An open period requires current, matching evidence and a passing limit check",
    )
}

pub(crate) fn install(builder: HomeBuilder<FundProgram>) -> HomeBuilder<FundProgram> {
    builder
        .bind_recipe::<SignoffQuestion>(|r, period| {
            let quote = r
                .field(*period, AccountingPeriod::QUOTE)?
                .present()
                .ok_or(Refused(RiskRefusal::Missing))?;
            let fx = r
                .field(quote, DealerQuote::FX_MICROS)?
                .present()
                .ok_or(Refused(RiskRefusal::Missing))?;
            if fx <= 0 {
                return Err(Refused(RiskRefusal::Invalid));
            }
            let run = r
                .field(*period, AccountingPeriod::RUN)?
                .present()
                .ok_or(Refused(RiskRefusal::Missing))?;
            let scenario = r
                .field(run, VarRun::SCENARIO)?
                .present()
                .ok_or(Refused(RiskRefusal::Missing))?;
            let book = r
                .field(scenario, Scenario::BOOK)?
                .present()
                .ok_or(Refused(RiskRefusal::Missing))?;
            let Some(Verdict::Proved(crate::WithinLimits(net_cents))) =
                r.output::<RiskLimitCheck>(book)?
            else {
                return Err(Refused(RiskRefusal::Invalid));
            };
            Ok(SignoffBasis {
                net_cents,
                limit_cents: r
                    .field(book, Book::LIMIT_CENTS)?
                    .present()
                    .ok_or(Refused(RiskRefusal::Missing))?,
                fx_micros: fx,
                expires_at: r
                    .field(quote, DealerQuote::EXPIRES_AT)?
                    .present()
                    .ok_or(Refused(RiskRefusal::Missing))?,
            })
        })
        .bind_answer_check::<RiskSignoff>(|_, approved, _, work| {
            work.charge(1, ChargedBytes::ZERO)?;
            if !approved {
                return Err(AnswerRejection::refused(RiskRefusal::Invalid));
            }
            Ok(())
        })
        .bind_case::<CloseAccountingPeriod>(|r, id, _| {
            let period = EntityRef::<AccountingPeriod>::new(id)?;
            let quote = r
                .field(period, AccountingPeriod::QUOTE)?
                .present()
                .ok_or_else(blocked)?;
            Ok(r.case(CloseCase {
                state: r
                    .field(period, AccountingPeriod::STATE)?
                    .present()
                    .ok_or_else(blocked)?,
                run: r
                    .field(period, AccountingPeriod::RUN)?
                    .present()
                    .ok_or_else(blocked)?,
                fx_micros: r
                    .field(quote, DealerQuote::FX_MICROS)?
                    .present()
                    .ok_or_else(blocked)?,
                expiry: r
                    .field(quote, DealerQuote::EXPIRES_AT)?
                    .present()
                    .ok_or_else(blocked)?,
            }))
        })
}

pub fn request_signoff(
    s: &Session<FundProgram>,
    period: EntityRef<AccountingPeriod>,
) -> Result<EntityRef<RiskSignoff>, Error> {
    Ok(s.act(Run::fresh(period, RequestSignoff {}), |d, _| {
        let p = d.get_row(period)?.ok_or_else(blocked)?;
        if p.state != PeriodState::Open {
            return Err(blocked());
        }
        d.rely_on(p.run)?;
        d.rely_on_valid(p.quote)?;
        Ok(d.request_answer::<RiskSignoff>(period)?.row())
    })?
    .executed()?
    .0)
}

pub fn sign(
    s: &Session<FundProgram>,
    head: &ReviewedHead,
    key: RunKey,
    signoff: EntityRef<RiskSignoff>,
) -> Result<Acted<()>, Error> {
    let request = Derivation::application(RecordRiskSignoff::ACTION.name())
        .fixed(&signoff.id().to_le_bytes())
        .finish();
    s.act(
        Run::reviewed(
            head,
            key.with_request(request),
            signoff.id(),
            RecordRiskSignoff { signoff },
        ),
        |d, _| {
            let period = d
                .read_field(signoff, RiskSignoff::PERIOD)?
                .ok_or_else(blocked)?;
            let p = d.get_row(period)?.ok_or_else(blocked)?;
            if p.state != PeriodState::Open {
                return Err(blocked());
            }
            d.rely_on(p.run)?;
            d.rely_on_valid(p.quote)?;
            d.answer(signoff, true)
        },
    )
}

pub fn close_period(
    s: &Session<FundProgram>,
    plan: &ActionPlan<CloseAccountingPeriod>,
) -> Result<Acted<()>, Error> {
    let period = EntityRef::<AccountingPeriod>::new(plan.subject())?;
    // This pin provides the public verdict for the caller. The signoff
    // recipe also observes the check, so rely_on guards it through seal.
    let pin = s.pin()?;
    s.act(Run::approved(plan), |d, input| {
        let p = d.get_row(period)?.ok_or_else(blocked)?;
        if p.state != PeriodState::Open
            || d.read_field(input.signoff, RiskSignoff::PERIOD)? != Some(period)
            || !d.rely_on(input.signoff)?
        {
            return Err(blocked());
        }
        d.rely_on(p.run)?;
        let scenario = d.read_field(p.run, VarRun::SCENARIO)?.ok_or_else(blocked)?;
        let book = d
            .read_field(scenario, Scenario::BOOK)?
            .ok_or_else(blocked)?;
        let desk = d.read_field(book, Book::DESK)?.ok_or_else(blocked)?;
        if d.read_field(p.quote, DealerQuote::DESK)? != Some(desk)
            || pin.check::<RiskLimitCheck>(book)? != CheckVerdict::Pass
        {
            return Err(blocked());
        }
        d.rely_on_valid(p.quote)?;
        d.require_unbroken::<PeriodCloseReferences, _>(desk)?;
        d.set(period, AccountingPeriod::STATE, PeriodState::Closed)
    })
}
