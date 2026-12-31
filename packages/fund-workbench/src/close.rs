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
    Acted, ActionPlan, AnswerRejection, ChargedBytes, Demanded::Refused, Error, HomeBuilder,
    ReviewedHead, Run, RunKey, Session, SnapshotRead,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "fund.period_state")]
#[repr(u8)]
pub enum PeriodState {
    Open = 1,
    Closed = 2,
}

#[derive(WorthSchema)]
#[worth(entity = "fund.period", frozen_when(STATE = PeriodState::Closed))]
pub struct AccountingPeriod {
    pub name: Label<64>,
    pub state: PeriodState,
    #[worth(weak_ref = "answer identity is validated by Draft::rely_on")]
    pub run: EntityRef<VarRun>,
    #[worth(link = PeriodQuote)]
    pub quote: EntityRef<DealerQuote>,
}
#[derive(WorthSchema)]
#[worth(
    relation = "fund.period_quote",
    from = AccountingPeriod,
    to = DealerQuote,
    max_out = 1,
    on_delete = block
)]
pub struct PeriodQuote;
/// Closing notes are part of the period's frozen disclosure class.
#[derive(WorthSchema)]
#[worth(entity = "fund.period_note", disclosed_with = AccountingPeriod)]
pub struct PeriodNote {
    pub period: EntityRef<AccountingPeriod>,
    pub text: Label<64>,
}
#[derive(WorthAction)]
#[worth(action = "fund.annotate", writes(PeriodNote))]
pub struct AnnotatePeriod {}

#[derive(WorthAction)]
#[worth(action = "fund.begin_period", writes(AccountingPeriod, PeriodQuote))]
pub struct BeginPeriod {}
#[derive(WorthAction)]
#[worth(action = "fund.rename", writes(AccountingPeriod::NAME))]
pub struct RenamePeriod {}

pub fn begin_period(
    s: &Session<FundProgram>,
    run: EntityRef<VarRun>,
    quote: EntityRef<DealerQuote>,
    name: Label<64>,
) -> Result<EntityRef<AccountingPeriod>, Error> {
    Ok(s.act::<BeginPeriod, _>(Run::Fresh, run.id(), None, |d| {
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
#[worth(namespace = "fund.signoff_basis", structural)]
pub struct SignoffBasis {
    pub net_cents: i64,
    pub limit_cents: i64,
    pub fx_micros: i64,
    pub expires_at: Timestamp,
}

#[derive(WorthProducer)]
#[worth(
    producer = "fund.signoff",
    evaluation = fresh,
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
#[derive(WorthSchema)]
#[worth(entity = "fund.risk_signoff", answers = SignoffQuestion)]
pub struct RiskSignoff {
    pub period: EntityRef<AccountingPeriod>,
    #[worth(evidence)]
    pub asked: EvidenceRef<SignoffQuestion>,
    #[worth(answer = person)]
    pub approved: Option<bool>,
}
#[derive(WorthAction)]
#[worth(action = "fund.request_signoff", writes(RiskSignoff))]
pub struct RequestSignoff {}
#[derive(WorthAction)]
#[worth(action = "fund.record_signoff", basis = reviewed, writes(RiskSignoff))]
pub struct RecordRiskSignoff {
    pub signoff: EntityRef<RiskSignoff>,
}

#[derive(WorthSchema)]
#[worth(entity = "fund.close_case")]
pub struct CloseCase {
    pub state: PeriodState,
    #[worth(weak_ref = "immutable approval evidence names the supplied answer")]
    pub run: EntityRef<VarRun>,
    pub fx_micros: i64,
    #[worth(valid_until)]
    pub expiry: Timestamp,
}
#[derive(WorthProducer)]
#[worth(
    producer = "fund.close_case_of",
    evaluation = fresh,
    required,
    case = CloseCase,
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
    action = "fund.close",
    writes(AccountingPeriod::STATE),
    quorum = TWO_OFFICERS,
    approves = CloseCaseOf
)]
pub struct CloseAccountingPeriod {
    pub signoff: EntityRef<RiskSignoff>,
}

fn blocked() -> Error {
    Error::Invariant {
        rule: "fund.close",
        message: "An open period requires current, matching evidence and a passing limit check"
            .into(),
    }
}

pub(crate) fn install(builder: HomeBuilder<FundProgram>) -> HomeBuilder<FundProgram> {
    builder
        .recipe::<SignoffQuestion>(|r, period| {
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
                r.produced::<RiskLimitCheck, _>(book)?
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
        .admit_answer::<RiskSignoff>(|_, approved, _, work| {
            work.charge(1, ChargedBytes::ZERO)?;
            if !approved {
                return Err(AnswerRejection::refused(RiskRefusal::Invalid));
            }
            Ok(())
        })
        .approval_case::<CloseAccountingPeriod>(|r, id, _| {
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
    Ok(
        s.act::<RequestSignoff, _>(Run::Fresh, period.id(), None, |d| {
            let p = d.row(period)?;
            if p.state != PeriodState::Open {
                return Err(blocked());
            }
            d.rely_on(p.run)?;
            d.rely_on_valid(p.quote)?;
            Ok(d.ask::<RiskSignoff>(period)?.row())
        })?
        .executed()?
        .0,
    )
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
    s.act_reviewed::<RecordRiskSignoff, _>(
        head,
        key.with_request(request),
        signoff.id(),
        None,
        |d| {
            let period = d.field(signoff, RiskSignoff::PERIOD)?.ok_or_else(blocked)?;
            let p = d.row(period)?;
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
    s.act_approved(Run::Fresh, plan, None, |d, input| {
        let p = d.row(period)?;
        if p.state != PeriodState::Open
            || d.field(input.signoff, RiskSignoff::PERIOD)? != Some(period)
            || !d.rely_on(input.signoff)?
        {
            return Err(blocked());
        }
        d.rely_on(p.run)?;
        let scenario = d.field(p.run, VarRun::SCENARIO)?.ok_or_else(blocked)?;
        let book = d.field(scenario, Scenario::BOOK)?.ok_or_else(blocked)?;
        let desk = d.field(book, Book::DESK)?.ok_or_else(blocked)?;
        if d.field(p.quote, DealerQuote::DESK)? != Some(desk)
            || pin.check::<RiskLimitCheck>(book)? != CheckVerdict::Pass
        {
            return Err(blocked());
        }
        d.rely_on_valid(p.quote)?;
        d.require_unbroken::<PeriodCloseReferences, _>(desk)?;
        d.set(period, AccountingPeriod::STATE, PeriodState::Closed)
    })
}
