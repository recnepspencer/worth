//! One funded original driver serializes claim acquisition and disposition.
use super::*;
use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableRecoveryClaimIdentity, RecoveryClaimDisposition,
};

pub struct QueryRecoveryJournalAdmission<'a> {
    journal: &'a WorthQueryDispatchJournal,
    driver: DispatchJournalDriver<'a>,
}
impl WorthQueryDispatchJournal {
    pub fn begin_recovery_admission(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<QueryRecoveryJournalAdmission<'_>, QueryDispatchJournalDenial> {
        let driver = DispatchJournalDriver::lock(self, request)?;
        let medium = self.installed_medium()?;
        driver.settle(medium.as_ref(), request)?;
        Ok(QueryRecoveryJournalAdmission {
            journal: self,
            driver,
        })
    }
    pub fn recovery_claim_open_on(&self, branch: u64) -> Result<bool, QueryDispatchJournalDenial> {
        self.installed_medium()?;
        let state = self.state();
        let state = state
            .as_ref()
            .ok_or(QueryDispatchJournalDenial::JournalUnavailable)?;
        if state.pending.is_some() {
            return Err(QueryDispatchJournalDenial::PublicationPending);
        }
        state.ledger.recovery.open_on(branch)
    }

    /// Recover the branch of an old claim before admitting the Home to serve.
    pub fn attribute_legacy_recovery_claim(
        &self,
        original: DurableCompositeCommitIdentity,
        branch: u64,
    ) -> Result<(), QueryDispatchJournalDenial> {
        let mut state = self.state();
        let state = state
            .as_mut()
            .ok_or(QueryDispatchJournalDenial::JournalUnavailable)?;
        if state.pending.is_some() {
            return Err(QueryDispatchJournalDenial::PublicationPending);
        }
        state.ledger.recovery.attribute_legacy(original, branch)
    }

    pub fn recorded_recovery_claim(
        &self,
        original: &DurableCompositeCommitIdentity,
    ) -> Result<Option<QueryRecordedRecoveryClaim>, QueryDispatchJournalDenial> {
        let medium = self.installed_medium()?;
        if original.owner().home() != medium.home() {
            return Err(QueryDispatchJournalDenial::ForeignHome);
        }
        let state = self.state();
        let state = state
            .as_ref()
            .ok_or(QueryDispatchJournalDenial::JournalUnavailable)?;
        if state.pending.is_some() {
            return Err(QueryDispatchJournalDenial::PublicationPending);
        }
        Ok(state.ledger.recovery.claim(original))
    }
    pub fn recorded_recovery_claims(
        &self,
    ) -> Result<Vec<QueryRecordedRecoveryClaim>, QueryDispatchJournalDenial> {
        self.installed_medium()?;
        let state = self.state();
        let state = state
            .as_ref()
            .ok_or(QueryDispatchJournalDenial::JournalUnavailable)?;
        if state.pending.is_some() {
            return Err(QueryDispatchJournalDenial::PublicationPending);
        }
        Ok(state.ledger.recovery.claims().collect())
    }
}
impl QueryRecoveryJournalAdmission<'_> {
    pub fn claim(
        &self,
        original: &DurableCompositeCommitIdentity,
    ) -> Result<Option<QueryRecordedRecoveryClaim>, QueryDispatchJournalDenial> {
        self.journal.recorded_recovery_claim(original)
    }
    pub fn acquire(
        &self,
        claim: QueryRecoveryClaim,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<QueryRecordedRecoveryClaim, QueryDispatchJournalDenial> {
        let medium = self.journal.installed_medium()?;
        self.driver.publish(
            medium.as_ref(),
            QueryDispatchRecordIntent::Recovery(QueryRecoveryRecord::Claim(claim)),
            request,
        )?;
        self.claim(&claim.original)?
            .ok_or(QueryDispatchJournalDenial::OwnerUnavailable)
    }
    pub fn dispose(
        &self,
        original: &DurableCompositeCommitIdentity,
        claim: DurableRecoveryClaimIdentity,
        terminal: RecoveryClaimDisposition,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryDispatchJournalDenial> {
        let current = self
            .claim(original)?
            .ok_or(QueryDispatchJournalDenial::MalformedFrame)?;
        if current.identity != claim {
            return Err(QueryDispatchJournalDenial::StaleIncarnation);
        }
        if let Some(recorded) = current.terminal {
            return if recorded == terminal {
                Ok(())
            } else {
                Err(QueryDispatchJournalDenial::MalformedFrame)
            };
        }
        let medium = self.journal.installed_medium()?;
        self.driver
            .publish(
                medium.as_ref(),
                QueryDispatchRecordIntent::Recovery(QueryRecoveryRecord::Disposition {
                    claim,
                    terminal,
                }),
                request,
            )
            .map(|_| ())
    }
}
