//! Request-aware serialization of recorded acceptance and live-custody cutover.
use super::*;

pub struct QueryInboundJournalAdmission<'a> {
    pub journal: &'a WorthQueryDispatchJournal,
    pub driver: DispatchJournalDriver<'a>,
}
impl WorthQueryDispatchJournal {
    pub fn begin_inbound_admission(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<QueryInboundJournalAdmission<'_>, QueryDispatchJournalDenial> {
        let driver = DispatchJournalDriver::lock(self, request)?;
        if let Some(medium) = self.medium.get() {
            driver.settle(medium.as_ref(), request)?;
        }
        Ok(QueryInboundJournalAdmission {
            journal: self,
            driver,
        })
    }
}
impl QueryInboundJournalAdmission<'_> {
    pub fn next_message_after(&self, position: u64) -> Option<QueryInboundRecordedMessage> {
        self.journal
            .state()
            .as_ref()?
            .ledger
            .inbound
            .next_after(position)
    }
    pub fn message(&self, key: &QueryInboundMessageKey) -> Option<QueryInboundRecordedMessage> {
        self.journal
            .state()
            .as_ref()?
            .ledger
            .inbound
            .messages()
            .get(key)
            .cloned()
    }
    pub fn is_rejected(&self, key: &QueryInboundMessageKey) -> bool {
        self.journal
            .state()
            .as_ref()
            .and_then(|state| state.ledger.inbound.messages().get(key))
            .is_some_and(|message| message.rejected)
    }

    pub fn acknowledge(
        &self,
        key: QueryInboundMessageKey,
        terminal: &crate::domain_computation::primary_graph::provider::WorthQueryCanonicalInboundCompletion,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryDispatchJournalDenial> {
        if !self.journal.is_durable() {
            return Ok(());
        }
        let recorded = self
            .message(&key)
            .ok_or(QueryDispatchJournalDenial::MalformedFrame)?;
        let home = self.journal.installed_medium()?.home();
        if !terminal.matches_recorded_message(&recorded.accepted, home) {
            return Err(QueryDispatchJournalDenial::MalformedFrame);
        }
        let completion_world = terminal.completion_world_commit().ordinal();
        if let Some(existing) = recorded.acknowledgement {
            return if existing == completion_world {
                Ok(())
            } else {
                Err(QueryDispatchJournalDenial::MalformedFrame)
            };
        }
        self.publish(
            QueryInboundRecord::Acknowledged {
                message: key,
                completion_world,
            },
            request,
        )
    }
    /// Retain a refusal of this exact accepted occurrence without an invented completion.
    pub fn reject(
        &self,
        accepted: &crate::domain_computation::application_aftermath::WorthQueryAcceptedInboundOccurrence,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryDispatchJournalDenial> {
        if !self.journal.is_durable() {
            return Ok(());
        }
        let claims = accepted.claims();
        let key = QueryInboundMessageKey::from_claims(claims);
        let source = QueryInboundDispatchSource::from_owner(accepted.owner())?;
        {
            let state = self.journal.state();
            let recorded = state
                .as_ref()
                .and_then(|state| state.ledger.inbound.messages().get(&key))
                .ok_or(QueryDispatchJournalDenial::MalformedFrame)?;
            if recorded.accepted.claims.signed_meaning_digest != claims.signed_meaning_digest
                || recorded.accepted.operation != accepted.operation()
                || recorded.accepted.source != source
                || recorded.acknowledgement.is_some()
            {
                return Err(QueryDispatchJournalDenial::MalformedFrame);
            }
            if recorded.rejected {
                return Ok(());
            }
        }
        self.publish(QueryInboundRecord::Rejected { message: key }, request)
    }

    pub fn expire_rejected(
        &self,
        expiry: crate::domain_computation::application_aftermath::external_effect::inbound::custody::cleanup::ExpiredInboundMessage,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryDispatchJournalDenial> {
        let key = expiry.key();
        let Some(recorded) = self.message(key) else {
            return Ok(());
        };
        if !recorded.rejected
            || recorded.accepted.claims.correlation_token != *expiry.correlation().digest().bytes()
        {
            return Err(QueryDispatchJournalDenial::MalformedFrame);
        }
        self.publish(
            QueryInboundRecord::Expired {
                message: key.clone(),
            },
            request,
        )
    }

    pub fn expire(
        &self,
        expiry: crate::domain_computation::application_aftermath::external_effect::inbound::custody::cleanup::ExpiredInboundMessage,
        terminal: &crate::domain_computation::primary_graph::provider::WorthQueryCanonicalInboundCompletion,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryDispatchJournalDenial> {
        let key = expiry.key();
        let Some(recorded) = self.message(key) else {
            return Ok(());
        };
        if expiry.correlation() != terminal.correlation()
            || recorded.acknowledgement != Some(terminal.completion_world_commit().ordinal())
            || !terminal.matches_recorded_message(
                &recorded.accepted,
                self.journal.installed_medium()?.home(),
            )
        {
            return Err(QueryDispatchJournalDenial::MalformedFrame);
        }
        self.publish(
            QueryInboundRecord::Expired {
                message: key.clone(),
            },
            request,
        )
    }
    pub fn publish(
        &self,
        record: QueryInboundRecord,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryDispatchJournalDenial> {
        let Some(medium) = self.journal.medium.get() else {
            return Ok(());
        };
        self.driver
            .publish(
                medium.as_ref(),
                QueryDispatchRecordIntent::Inbound(record),
                request,
            )
            .map(drop)
    }
}
