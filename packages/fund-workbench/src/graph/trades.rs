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
    s.preview(
        Run::fresh(TradeOrder {
            op: TradeOp::SetValue { trade, value },
        }),
        |_, preview| preview.with_job(|job| job.ask::<Blotter>(&trade)),
    )
}

pub fn stage_trade(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
    value: i64,
) -> Result<WorkspaceGesture<FundProgram>, Error> {
    let gesture = s.begin_gesture()?;
    gesture
        .act(Run::fresh(TradeOrder {
            op: TradeOp::SetValue { trade, value },
        }))?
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
                let preparation =
                    self.question
                        .want(offer.shown(), self.portfolio, |ticket, value, _| {
                            prepared = Some((ticket, value));
                            Ok(())
                        });
                let delivery = match preparation {
                    Err(error) => self.display.refuse(offer, error)?,
                    Ok(()) => {
                        if let Some((ticket, value)) = prepared {
                            self.question.finish(ticket, JobEnd::Answered(value))?;
                        }
                        self.display.accept(offer)?
                    }
                };
                match delivery {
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
