use super::*;

#[worth_query_host::question(name = "fund.blotter")]
pub fn blotter(
    r: &Reads<'_, FundProgram, Blotter>,
    t: &EntityRef<Trade>,
) -> Result<i64, Demanded<RiskRefusal>> {
    r.output::<crate::TradeSettle>(*t)?
        .ok_or(Refused(RiskRefusal::Missing))
}

pub fn preview_trade(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
    value: i64,
) -> Result<Reply<i64, RiskRefusal>, Error> {
    s.with(Trade::edit(trade).value_cents(value))?
        .settled()?
        .1
        .inspect(|preview| preview.with_job(|job| job.ask::<Blotter>(&trade)))
}

pub fn stage_trade(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
    value: i64,
) -> Result<Session<FundProgram>, Error> {
    let gesture = s.begin_gesture()?;
    gesture.act(Trade::edit(trade).value_cents(value))?;
    Ok(gesture)
}

/// The rendered amount depends on the complete readiness question.
#[worth_query_host::read(program=FundProgram,name="fund.readiness_screen")]
pub fn fund_readiness(r: &Reads, portfolio: EntityRef<Portfolio>) -> worth_query_host::Answer<i64> {
    Ok(r.current::<FundReadinessQuestion>(&portfolio)?.cents)
}
