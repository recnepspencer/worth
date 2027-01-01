//! The signatory confirms a specific run on a reviewed head. Two other
//! officers approve the latest close case. The transaction relies on both
//! durable answers and the quote through publication.
use crate::{Book, DealerQuote, FundProgram, Hedge, RiskLimitCheck, RiskRefusal, Scenario, VarRun};
use std::num::NonZeroU8;
use worth::prelude::Demanded::Refused;
use worth::prelude::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.period_state")]
#[repr(u8)]
pub enum PeriodState {
    Open = 1,
    Closed = 2,
}

#[entity(name = "fund.period", frozen_when(STATE = PeriodState::Closed))]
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

#[read(program = FundProgram, name = "fund.period_fx")]
pub fn period_fx(r: &Reads, period: EntityRef<AccountingPeriod>) -> Answer<i64> {
    r.at(period).quote()?.fx_micros()
}

#[question(name = "fund.signoff",about=AccountingPeriod,
    answered_by=person(row=RiskSignoff,name="fund.risk_signoff",field=period,value=bool))]
pub fn signoff_question(
    r: &Reads<'_, FundProgram, SignoffQuestion>,
    period: &EntityRef<AccountingPeriod>,
) -> Result<SignoffBasis, Demanded<RiskRefusal>> {
    let p = r.at(*period);
    let quote = p.quote()?;
    let fx = quote.fx_micros()?;
    if fx <= 0 {
        return Err(Refused(RiskRefusal::Invalid));
    }
    let book = p.run()?.scenario()?.book()?;
    let Some(Verdict::Proved(crate::WithinLimits(net_cents))) =
        r.output::<RiskLimitCheck>(book.reference())?
    else {
        return Err(Refused(RiskRefusal::Invalid));
    };
    Ok(SignoffBasis {
        net_cents,
        limit_cents: book.limit_cents()?,
        fx_micros: fx,
        expires_at: quote.expires_at()?,
    })
}

#[admit(for = RiskSignoff)]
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
#[worth(binary, name = "fund.close_case")]
pub struct CloseCase {
    pub state: PeriodState,
    #[worth(weak_ref = "immutable approval evidence names the supplied answer")]
    pub run: EntityRef<VarRun>,
    pub fx_micros: i64,
    #[worth(valid_until)]
    pub expiry: Timestamp,
}
#[read(program=FundProgram,name="fund.close_case_of")]
pub fn close_case_of(r: &Reads, period: EntityRef<AccountingPeriod>) -> Answer<CloseCase> {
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

// Each approval stage must bind its attempt to both the current run and
// the quote's expiry field. Publication checks the evidence from these reads.
fn require_close_evidence<A>(
    d: &mut Draft<'_, FundProgram, A>,
    run: EntityRef<VarRun>,
    quote: EntityRef<DealerQuote>,
) -> Result<(), Error> {
    let _current_run = d.read_answer(run)?;
    let _quote_deadline = d
        .read_field(quote, DealerQuote::EXPIRES_AT)?
        .ok_or_else(blocked)?;
    Ok(())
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
    s.execute(&s.plan((head, key, RecordRiskSignoff { signoff }))?, None)
}

pub fn close_period(
    s: &Session<FundProgram>,
    plan: &Plan<CloseAccountingPeriod>,
) -> Result<(), Error> {
    s.execute(plan, None)
}

#[part()]
impl PeriodActions {
    #[action(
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
        require_close_evidence(d, run, quote)?;
        d.insert(NewAccountingPeriod { name, run, quote })
    }

    #[action(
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

    #[action(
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
        require_close_evidence(d, p.run, p.quote)?;
        d.ask::<SignoffQuestion>(period)
    }

    #[action(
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
        require_close_evidence(d, p.run, p.quote)?;
        d.answer(signoff, true)
    }

    #[action(
    name = "fund.close",
    subject = period,
    writes(AccountingPeriod::STATE),
    quorum(TWO_OFFICERS, reviewing=close_case_of)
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
        require_close_evidence(d, p.run, p.quote)?;
        let scenario = d.read_field(p.run, VarRun::SCENARIO)?.ok_or_else(blocked)?;
        let book = d
            .read_field(scenario, Scenario::BOOK)?
            .ok_or_else(blocked)?;
        let desk = d.read_field(book, Book::DESK)?.ok_or_else(blocked)?;
        if d.read_field(p.quote, DealerQuote::DESK)? != Some(desk) {
            return Err(blocked());
        }
        d.unbroken(Hedge::TARGET_LOT, desk)?;
        d.set(period, AccountingPeriod::STATE, PeriodState::Closed)
    }
}
