use super::*;

/// Strong custody held by the caller outside its disposable execution result.
#[must_use]
pub struct AnchoredRecordPublicationRecovery(pub(super) Recovery<RecordPublication>);
pub enum AnchoredRecordPublicationResume {
    Ready(AnchoredRecordPublicationOperation),
    Busy(AnchoredRecordPublicationRecovery),
    Stopped(AnchoredRecordStoppedPublication),
    Terminal(AnchoredRecordPublicationObservation),
}
#[must_use]
pub struct AnchoredRecordStoppedPublication(pub(super) Stopped<RecordPublication>);
pub enum AnchoredRecordStoppedPoll {
    Pending(AnchoredRecordStoppedPublication),
    Settled(AnchoredRecordPublicationObservation),
    Failed(AnchoredRecordPublicationFailureCustody),
}

impl AnchoredRecordPublicationRecovery {
    pub fn observe(&self) -> AnchoredRecordPublicationObservation {
        self.0.publication.observe()
    }

    pub fn resume(self) -> AnchoredRecordPublicationResume {
        use AnchoredRecordPublicationResume as Outcome;
        if self.0.publication.state().progress.terminal.is_some() {
            return Outcome::Terminal(self.observe());
        }
        match self.0.resume(true) {
            Resume::Ready(operation) => {
                Outcome::Ready(AnchoredRecordPublicationOperation(operation))
            }
            Resume::Busy => Outcome::Busy(self),
            Resume::Stopped(stopped) => Outcome::Stopped(AnchoredRecordStoppedPublication(stopped)),
        }
    }

    pub fn stop(self) -> AnchoredRecordStoppedPublication {
        self.0.stop();
        let Resume::Stopped(stopped) = self.0.resume(true) else {
            unreachable!("the publication was stopped");
        };
        AnchoredRecordStoppedPublication(stopped)
    }
}

impl AnchoredRecordStoppedPublication {
    pub fn observe(&self) -> AnchoredRecordPublicationObservation {
        self.0.publication.observe()
    }

    /// Explicit cancellation may synchronize with the current physical cutover.
    /// Observer loss or stop-advancement alone never withdraws effect authority.
    pub fn request_cancellation(&self) {
        let accepted = self.0.publication.state().progress.accepted.clone();
        if let Some(step) = accepted {
            step.cancel();
        }
    }

    pub fn settle(self, records: &AnchoredRecords<'_>) -> AnchoredRecordStoppedPoll {
        match self.0.settle(records) {
            StoppedPoll::Pending(stopped) => AnchoredRecordStoppedPoll::Pending(Self(stopped)),
            StoppedPoll::Settled(stopped) => {
                AnchoredRecordStoppedPoll::Settled(stopped.publication.observe())
            }
            StoppedPoll::Failed(stopped, cause) => {
                AnchoredRecordStoppedPoll::Failed(AnchoredRecordPublicationFailureCustody {
                    stopped: Self(stopped),
                    cause,
                })
            }
        }
    }
}
