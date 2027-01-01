//! The signatory confirms a specific run on a reviewed head. Two other
//! officers approve the latest close case. The transaction relies on both
//! durable answers and the quote through publication.
use crate::settlement::risk_stop;
use crate::{Book, DealerQuote, FundProgram, Hedge, RiskLimitCheck, RiskRefusal, Scenario, VarRun};
use std::num::NonZeroU8;
use worth_query_decl::*;
use worth_query_host::{
    ChargedBytes,
    Demanded::{self, Refused},
    Draft, Error, IdempotencyKey, Plan, Reads, ReviewedHead, Session, Work,
};
use worth_query_open::{AnswerRejection, UploadedParts};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.period_state")]
#[repr(u8)]
pub enum PeriodState {
    Open = 1,
    Closed = 2,
}

#[worth_query_decl::entity(name = "fund.period", frozen_when(STATE = PeriodState::Closed))]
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
#[worth(name = "fund.period_note",edits(insert,set(text)), in_class(AccountingPeriod via period))]
pub struct PeriodNote {
    pub period: EntityRef<AccountingPeriod>,
    pub text: Label<64>,
}

pub fn begin_period(
    s: &Session<FundProgram>,
    run: EntityRef<VarRun>,
    quote: EntityRef<DealerQuote>,
    name: Label<64>,
) -> Result<EntityRef<AccountingPeriod>, Error> {
    s.act(BeginPeriod { run, quote, name })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.signoff_basis", structural)]
pub struct SignoffBasis {
    pub net_cents: i64,
    pub limit_cents: i64,
    pub fx_micros: i64,
    pub expires_at: Timestamp,
}

#[worth_query_host::read(name = "fund.period_fx")]
pub fn period_fx(r: &Reads, period: EntityRef<AccountingPeriod>) -> worth_query_host::Answer<i64> {
    r.at(period).quote()?.fx_micros()
}

#[worth_query_host::question(name = "fund.signoff",about=AccountingPeriod,
    answered_by=person(row=RiskSignoff,name="fund.risk_signoff",field=period,value=bool))]
pub fn signoff_question(
    r: &Reads<'_, FundProgram, SignoffQuestion>,
    period: &EntityRef<AccountingPeriod>,
) -> Result<SignoffBasis, Demanded<RiskRefusal>> {
    let p = r.at(*period);
    let quote = p.quote().map_err(risk_stop)?;
    let fx = quote.fx_micros().map_err(risk_stop)?;
    if fx <= 0 {
        return Err(Refused(RiskRefusal::Invalid));
    }
    let book = p
        .run()
        .map_err(risk_stop)?
        .scenario()
        .map_err(risk_stop)?
        .book()
        .map_err(risk_stop)?;
    let Some(Verdict::Proved(crate::WithinLimits(net_cents))) =
        r.output::<RiskLimitCheck>(book.reference())?
    else {
        return Err(Refused(RiskRefusal::Invalid));
    };
    Ok(SignoffBasis {
        net_cents,
        limit_cents: book.limit_cents().map_err(risk_stop)?,
        fx_micros: fx,
        expires_at: quote.expires_at().map_err(risk_stop)?,
    })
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
    r: &Reads<'_, FundProgram, CloseCaseOf>,
    period: EntityRef<AccountingPeriod>,
    _: &CloseAccountingPeriod,
) -> Result<CloseCase, Error> {
    let p = r.at(period);
    let quote = p.quote()?;
    Ok(CloseCase {
        state: p.state()?,
        run: p.run()?.reference(),
        fx_micros: quote.fx_micros()?,
        expiry: quote.expires_at()?,
    })
}

pub const TWO_OFFICERS: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::MIN.saturating_add(1),
    ability: Ability::Approve,
    distinct_from_authors: true,
};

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
    s.act(RequestSignoff { period })
}

pub fn sign(
    s: &Session<FundProgram>,
    head: &ReviewedHead,
    key: IdempotencyKey,
    signoff: EntityRef<RiskSignoff>,
) -> Result<(), Error> {
    s.execute(
        &s.plan_reviewed(head, key, RecordRiskSignoff { signoff })?,
        None,
    )
}

pub fn close_period(
    s: &Session<FundProgram>,
    plan: &Plan<CloseAccountingPeriod>,
) -> Result<(), Error> {
    s.execute(plan, None)
}

#[worth_query_decl::part()]
impl PeriodActions {
    #[worth_query_host::action(
    as = BeginPeriod,
    name = "fund.begin_period",
    subject = run,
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
        d.insert(NewAccountingPeriod { name, run, quote })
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

    #[worth_query_host::action(
    as = RequestSignoff,
    name = "fund.request_signoff",
    subject = period,
    writes(SignoffQuestion)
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
        d.ask::<SignoffQuestion>(period)
    }

    #[worth_query_host::action(
    name = "fund.record_signoff",
    basis = reviewed,
    subject = signoff,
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

    #[worth_query_host::action(
    name = "fund.close",
    subject = period,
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
        d.unbroken(Hedge::TARGET_LOT, desk)?;
        d.set(period, AccountingPeriod::STATE, PeriodState::Closed)
    }
}
