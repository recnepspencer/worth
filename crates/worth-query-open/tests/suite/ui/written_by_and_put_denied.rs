//! Per-field `written_by` / `initial` authority and deletion of `Draft::put`:
//! - an unlisted action cannot call `Draft::set` on a `written_by` field;
//! - `Draft::put` does not exist;
//! - `New{Entity}` omits `initial` fields so callers cannot set them directly.

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Draft, Error};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "auth.period_state")]
#[repr(u8)]
pub enum PeriodState {
    Open = 0,
    Closed = 1,
}

#[derive(WorthEntity)]
#[worth(name = "auth.period")]
pub struct Period {
    pub code: u64,
    #[worth(written_by(ClosePeriod), initial = PeriodState::Open)]
    pub state: PeriodState,
}

#[worth_query_host::action(name = "auth.begin_period", writes(Period))]
pub fn begin_period(
    d: &mut Draft<'_, Books, BeginPeriod>,
    period: EntityRef<Period>,
) -> Result<(), Error> {
    let _forged = NewPeriod {
        code: 1,
        state: PeriodState::Closed,
    };
    d.set(period, Period::STATE, PeriodState::Closed)?;
    d.put(
        period,
        Period {
            code: 1,
            state: PeriodState::Closed,
        },
    )?;
    Ok(())
}

#[worth_query_host::action(name = "auth.close_period", writes(Period::STATE))]
pub fn close_period(
    d: &mut Draft<'_, Books, ClosePeriod>,
    period: EntityRef<Period>,
) -> Result<(), Error> {
    d.set(period, Period::STATE, PeriodState::Closed)
}

worth_program! {
    pub struct Books;
    name: "auth.books",
    declare: [Period, BeginPeriod, ClosePeriod],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() {}
