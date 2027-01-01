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
    Acted, ActionPlan, ChargedBytes, Confined,
    Demanded::{self, Refused},
    Draft, Error, ReviewedHead, Run, RunKey, Session, SnapshotRead, Work,
};
use worth_query_open::{AnswerRejection, UploadedParts};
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
    #[worth(written_by(CloseAccountingPeriod), initial = PeriodState::Open)]
    pub state: PeriodState,
    #[worth(weak_ref = "answer identity is validated by Draft::read_answer")]
    pub run: EntityRef<VarRun>,
    #[worth(fk(name = "fund.period_quote", on_delete = block))]
    pub quote: EntityRef<DealerQuote>,
}

/// Closing notes are part of the period's frozen disclosure class.
#[derive(WorthEntity)]
#[worth(name = "fund.period_note", disclosed_with = AccountingPeriod)]
pub struct PeriodNote {
    pub period: EntityRef<AccountingPeriod>,
    pub text: Label<64>,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.annotate_op")]
#[repr(u8)]
pub enum AnnotateOp {
    Add {
        period: EntityRef<AccountingPeriod>,
        text: Label<64>,
    } = 0,
    Edit {
        note: EntityRef<PeriodNote>,
        text: Label<64>,
    } = 1,
}

#[worth_query_host::action(name = "fund.annotate", writes(PeriodNote))]
pub fn annotate_period(
    d: &mut Draft<'_, FundProgram, AnnotatePeriod>,
    op: AnnotateOp,
) -> Result<EntityRef<PeriodNote>, Error> {
    match op {
        AnnotateOp::Add { period, text } => d.insert(PeriodNote { period, text }),
        AnnotateOp::Edit { note, text } => {
            d.set(note, PeriodNote::TEXT, text)?;
            Ok(note)
        }
    }
}

#[worth_query_host::action(
    as = BeginPeriod,
    name = "fund.begin_period",
    subject = run,
    reads(VarRun, DealerQuote),
    writes(AccountingPeriod)
)]
pub fn begin_period_action(
    d: &mut Draft<'_, FundProgram, BeginPeriod>,
    run: EntityRef<VarRun>,
    quote: EntityRef<DealerQuote>,
    name: Label<64>,
) -> Result<EntityRef<AccountingPeriod>, Error> {
    d.read_answer(run)?;
    d.read_field(quote, DealerQuote::EXPIRES_AT)?;
    d.insert(NewAccountingPeriod { name, run, quote }.build()?)
}

#[worth_query_host::action(
    name = "fund.rename",
    subject = period,
    writes(AccountingPeriod::NAME)
)]
pub fn rename_period(
    d: &mut Draft<'_, FundProgram, RenamePeriod>,
    period: EntityRef<AccountingPeriod>,
    name: Label<64>,
) -> Result<(), Error> {
    d.set(period, AccountingPeriod::NAME, name)
}

pub fn begin_period(
    s: &Session<FundProgram>,
    run: EntityRef<VarRun>,
    quote: EntityRef<DealerQuote>,
    name: Label<64>,
) -> Result<EntityRef<AccountingPeriod>, Error> {
    Ok(s.act(Run::fresh(BeginPeriod { run, quote, name }))?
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

#[worth_query_host::recipe(
    name = "fund.signoff",
    reads(AccountingPeriod::{RUN, QUOTE}, DealerQuote::{FX_MICROS, EXPIRES_AT}, VarRun::SCENARIO, Scenario::BOOK, Book::LIMIT_CENTS)
)]
pub fn signoff_question(
    r: &Confined<'_, FundProgram, SignoffQuestion>,
    period: &EntityRef<AccountingPeriod>,
) -> Result<SignoffBasis, Demanded<RiskRefusal>> {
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
    let Some(Verdict::Proved(crate::WithinLimits(net_cents))) = r.output::<RiskLimitCheck>(book)?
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
#[worth_query_host::admit(for = RiskSignoff)]
pub fn admit_risk_signoff(
    _: &SignoffBasis,
    approved: &bool,
    _: &UploadedParts<'_, RiskSignoff>,
    work: &Work,
) -> Result<(), AnswerRejection<RiskRefusal>> {
    work.charge(1, ChargedBytes::ZERO)?;
    if !approved {
        return Err(AnswerRejection::refused(RiskRefusal::Invalid));
    }
    Ok(())
}

#[worth_query_host::action(
    as = RequestSignoff,
    name = "fund.request_signoff",
    subject = period,
    reads(AccountingPeriod, VarRun, DealerQuote),
    writes(RiskSignoff)
)]
pub fn request_signoff_action(
    d: &mut Draft<'_, FundProgram, RequestSignoff>,
    period: EntityRef<AccountingPeriod>,
) -> Result<EntityRef<RiskSignoff>, Error> {
    let p = d.get_row(period)?.ok_or_else(blocked)?;
    if p.state != PeriodState::Open {
        return Err(blocked());
    }
    d.read_answer(p.run)?;
    d.read_field(p.quote, DealerQuote::EXPIRES_AT)?;
    Ok(d.request_answer::<RiskSignoff>(period)?.row())
}

#[worth_query_host::action(
    name = "fund.record_signoff",
    basis = reviewed,
    subject = signoff,
    reads(AccountingPeriod, VarRun, DealerQuote),
    writes(RiskSignoff)
)]
pub fn record_risk_signoff(
    d: &mut Draft<'_, FundProgram, RecordRiskSignoff>,
    signoff: EntityRef<RiskSignoff>,
) -> Result<(), Error> {
    let period = d
        .read_field(signoff, RiskSignoff::PERIOD)?
        .ok_or_else(blocked)?;
    let p = d.get_row(period)?.ok_or_else(blocked)?;
    if p.state != PeriodState::Open {
        return Err(blocked());
    }
    d.read_answer(p.run)?;
    d.read_field(p.quote, DealerQuote::EXPIRES_AT)?;
    d.answer(signoff, true)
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
#[worth_query_host::approval_case(
    name = "fund.close_case_of",
    reads(AccountingPeriod::{RUN, STATE, QUOTE}, DealerQuote::{FX_MICROS, EXPIRES_AT})
)]
pub fn close_case_of(
    r: &Confined<'_, FundProgram, CloseCaseOf>,
    period: EntityRef<AccountingPeriod>,
    _: &CloseAccountingPeriod,
) -> Result<CloseCase, Error> {
    let quote = r
        .field(period, AccountingPeriod::QUOTE)?
        .present()
        .ok_or_else(blocked)?;
    Ok(CloseCase {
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
    })
}

pub const TWO_OFFICERS: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::MIN.saturating_add(1),
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[worth_query_host::action(
    name = "fund.close",
    subject = period,
    reads(RiskSignoff, VarRun, Scenario, Book, DealerQuote),
    writes(AccountingPeriod::STATE),
    quorum = TWO_OFFICERS,
    approves = CloseCaseOf
)]
pub fn close_accounting_period(
    d: &mut Draft<'_, FundProgram, CloseAccountingPeriod>,
    period: EntityRef<AccountingPeriod>,
    signoff: EntityRef<RiskSignoff>,
) -> Result<(), Error> {
    let p = d.get_row(period)?.ok_or_else(blocked)?;
    if p.state != PeriodState::Open
        || d.read_field(signoff, RiskSignoff::PERIOD)? != Some(period)
        || !d.read_answer(signoff)?
    {
        return Err(blocked());
    }
    d.read_answer(p.run)?;
    let scenario = d.read_field(p.run, VarRun::SCENARIO)?.ok_or_else(blocked)?;
    let book = d
        .read_field(scenario, Scenario::BOOK)?
        .ok_or_else(blocked)?;
    let desk = d.read_field(book, Book::DESK)?.ok_or_else(blocked)?;
    if d.read_field(p.quote, DealerQuote::DESK)? != Some(desk) {
        return Err(blocked());
    }
    d.read_field(p.quote, DealerQuote::EXPIRES_AT)?;
    d.require_unbroken::<PeriodCloseReferences, _>(desk)?;
    d.set(period, AccountingPeriod::STATE, PeriodState::Closed)
}

fn blocked() -> Error {
    Error::invariant_violation(
        "fund.close",
        "An open period requires current, matching evidence and a passing limit check",
    )
}

pub fn request_signoff(
    s: &Session<FundProgram>,
    period: EntityRef<AccountingPeriod>,
) -> Result<EntityRef<RiskSignoff>, Error> {
    Ok(s.act(Run::fresh(RequestSignoff { period }))?.executed()?.0)
}

pub fn sign(
    s: &Session<FundProgram>,
    head: &ReviewedHead,
    key: RunKey,
    signoff: EntityRef<RiskSignoff>,
) -> Result<Acted<()>, Error> {
    s.act(Run::reviewed(head, key, RecordRiskSignoff { signoff }))
}

pub fn close_period(
    s: &Session<FundProgram>,
    plan: &ActionPlan<CloseAccountingPeriod>,
) -> Result<Acted<()>, Error> {
    s.act(Run::approved(plan))
}
