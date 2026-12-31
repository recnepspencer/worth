use super::*;

#[worth_query_host::recipe(name = "fund.blotter", reads(Trade::VALUE_CENTS))]
pub fn blotter(
    r: &Confined<'_, FundProgram, Blotter>,
    t: &EntityRef<Trade>,
) -> Result<i64, Demanded<RiskRefusal>> {
    r.output::<crate::TradeSettle>(*t)?
        .ok_or(Refused(RiskRefusal::Missing))
}

pub fn preview_trade(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
    value: i64,
) -> Result<Answer<i64, RiskRefusal>, Error> {
    s.preview_act::<TradeOrder, _, _>(
        trade.id(),
        None,
        |d| d.set(trade, Trade::VALUE_CENTS, value),
        |(), preview| preview.with_job(|job| job.ask::<Blotter>(&trade)),
    )
}

pub fn stage_trade(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
    value: i64,
) -> Result<WorkspaceGesture<FundProgram>, Error> {
    let gesture = s.begin_gesture()?;
    gesture
        .act(Run::fresh(trade, TradeOrder), |d, _| {
            d.set(trade, Trade::VALUE_CENTS, value)
        })?
        .executed()?;
    Ok(gesture)
}

/// One portfolio per screen. Only a result bound to the accepted offer
/// can leave this object. Poll again after a superseded offer.
pub struct ReadinessDisplay {
    display: LiveDisplay<FundProgram>,
    question: DisplayQuestion<FundProgram, FundReadinessQuestion>,
    portfolio: EntityRef<Portfolio>,
}
impl ReadinessDisplay {
    pub fn new(s: &Session<FundProgram>, portfolio: EntityRef<Portfolio>) -> Result<Self, Error> {
        Ok(Self {
            display: s.live_display()?,
            question: DisplayQuestion::new(),
            portfolio,
        })
    }
    pub fn next_wake(&self) -> Result<Option<Timestamp>, Error> {
        self.display.next_wake()
    }
    pub fn poll(&mut self) -> Result<Option<i64>, Error> {
        match self.display.poll()? {
            DisplayFrame::Quiet | DisplayFrame::Pending { .. } => {}
            DisplayFrame::Withdrawn => self.question.withdraw(),
            DisplayFrame::Offered(offer) => {
                let mut prepared = None;
                self.question
                    .want(offer.shown(), self.portfolio, |ticket, value, _| {
                        prepared = Some((ticket, value));
                        Ok(())
                    })?;
                if let Some((ticket, value)) = prepared {
                    self.question.finish(ticket, JobEnd::Answered(value))?;
                }
                match self.display.accept(offer)? {
                    Accepted::Superseded => return Ok(None),
                    Accepted::Shown => {}
                    Accepted::Withdrawn => self.question.withdraw(),
                }
            }
        }
        let Some(shown) = self.display.shown() else {
            return Ok(None);
        };
        Ok(
            if let Some(JobStanding::Answered(value)) = self.question.standing(shown)? {
                (shown.as_of() < value.expires_at).then_some(value.cents)
            } else {
                None
            },
        )
    }
}
