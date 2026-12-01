//! The original owner shares Query's one publication driver and acknowledgment rule.
use super::*;
use journal::*;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    DurableProductBranchIncarnation, ProgramSupportObligationIdentity,
};
use worth_query_execution_obligations::facade::ledger_inspect;
impl QueryObligationHistory {
    pub fn retain_original_operation(
        &self,
        request: &ExecutionRequest<'_, '_>,
        data: QueryOriginalOperationData,
        branch: DurableProductBranchIncarnation,
    ) -> Result<
        (
            ProgramSupportObligationIdentity,
            Option<QueryObligationDenial>,
        ),
        QueryObligationDenial,
    > {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let driver = self.lock_publication()?;
        driver.finish_pending(medium.as_ref(), request)?;
        if self.is_branch_retired(branch.ordinal()) {
            return Err(QueryObligationDenial::ObligationSubjectMismatch);
        }
        let identity = {
            let mut state = self.state();
            let journal = state
                .journal
                .as_mut()
                .ok_or(QueryObligationDenial::SupportUnavailable)?;
            let position = journal
                .ledger
                .position()
                .checked_add(1)
                .and_then(std::num::NonZeroU64::new)
                .ok_or(QueryObligationDenial::IdentityExhausted)?;
            let identity = ProgramSupportObligationIdentity::from_recorded(medium.home(), position);
            journal.prepare_scoped(
                QueryOriginalOperationRecord::Retain(QueryOriginalOperationObligation {
                    identity,
                    data,
                    position: QueryOriginalOperationPosition::Initial,
                }),
                Some(branch),
            )?;
            identity
        };
        let pending = driver.finish_pending(medium.as_ref(), request).err();
        Ok((identity, pending))
    }
    pub fn original_operation(
        &self,
        request: &ExecutionRequest<'_, '_>,
        identity: ProgramSupportObligationIdentity,
        branch: DurableProductBranchIncarnation,
    ) -> Result<QueryOriginalOperationObligation, QueryObligationDenial> {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        if identity.home() != medium.home() {
            return Err(QueryObligationDenial::ForeignHome);
        }
        let driver = self.lock_publication()?;
        let owned = self.state().journal.as_ref().is_some_and(|journal| {
            journal
                .ledger
                .owns_original_operation(identity, branch, journal.pending.as_ref())
        });
        if !owned {
            return Err(QueryObligationDenial::UnknownObligation);
        }
        driver.finish_pending(medium.as_ref(), request)?;
        self.state()
            .journal
            .as_ref()
            .and_then(|journal| ledger_inspect::original_operations(&journal.ledger).get(&identity))
            .cloned()
            .ok_or(QueryObligationDenial::UnknownObligation)
    }
    /// Withdraw only while the journal proves there is no native effect to recover.
    pub fn withdraw_no_effect_original_operation(
        &self,
        request: &ExecutionRequest<'_, '_>,
        identity: ProgramSupportObligationIdentity,
    ) -> Result<bool, QueryObligationDenial> {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let driver = self.lock_publication()?;
        driver.finish_pending(medium.as_ref(), request)?;
        let withdrawable = {
            let state = self.state();
            state.active_original_execution_claim(identity).is_none()
                && state.original_position(identity)?.is_some_and(|position| {
                    matches!(
                        position,
                        QueryOriginalOperationPosition::Initial
                            | QueryOriginalOperationPosition::StoppedNoEffect
                    )
                })
        };
        if withdrawable {
            driver.publish(
                medium.as_ref(),
                QueryOriginalOperationRecord::Discharge { identity },
                request,
            )?;
        }
        if withdrawable {
            self.state().original_execution_claims.remove(&identity);
        }
        Ok(withdrawable)
    }

    /// Own classification of the original's native fate before observing its key.
    pub fn claim_original_recovery(
        &self,
        request: &ExecutionRequest<'_, '_>,
        identity: ProgramSupportObligationIdentity,
        claim: &Arc<()>,
    ) -> Result<(), QueryObligationDenial> {
        use QueryOriginalOperationPosition::{Resolving, StoppedNoEffect};
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let driver = self.lock_publication()?;
        driver.finish_pending(medium.as_ref(), request)?;
        let mut state = self.state();
        let current = state.original_position(identity)?;
        match state.active_original_execution_claim(identity) {
            Some(owner)
                if Arc::ptr_eq(&owner, claim)
                    && matches!(current, Some(Resolving | StoppedNoEffect)) =>
            {
                Ok(())
            }
            None if current == Some(Resolving) => {
                state
                    .original_execution_claims
                    .insert(identity, Arc::downgrade(claim));
                Ok(())
            }
            _ => Err(QueryObligationDenial::ObligationSubjectMismatch),
        }
    }

    pub fn progress_original_operation(
        &self,
        request: &ExecutionRequest<'_, '_>,
        record: QueryOriginalOperationRecord,
        expected: QueryOriginalOperationPosition,
        claim: &Arc<()>,
    ) -> Result<(), QueryObligationDenial> {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let driver = self.lock_publication()?;
        driver.finish_pending(medium.as_ref(), request)?;
        let (identity, position) = match record {
            QueryOriginalOperationRecord::Advance { identity, position } => {
                (identity, Some(position))
            }
            QueryOriginalOperationRecord::Discharge { identity } => (identity, None),
            QueryOriginalOperationRecord::Retain(_) => {
                return Err(QueryObligationDenial::ObligationSubjectMismatch)
            }
        };
        let current = self
            .state()
            .admit_original_progress(identity, position, expected, claim)?;
        if current != position {
            driver.publish(medium.as_ref(), record, request)?;
        }
        if position != Some(QueryOriginalOperationPosition::Resolving) {
            self.state().original_execution_claims.remove(&identity);
        }
        Ok(())
    }
}

impl QueryObligationState {
    fn original_position(
        &self,
        identity: ProgramSupportObligationIdentity,
    ) -> Result<Option<QueryOriginalOperationPosition>, QueryObligationDenial> {
        let journal = self
            .journal
            .as_ref()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        Ok(ledger_inspect::original_operations(&journal.ledger)
            .get(&identity)
            .map(|row| row.position))
    }

    fn active_original_execution_claim(
        &self,
        identity: ProgramSupportObligationIdentity,
    ) -> Option<Arc<()>> {
        self.original_execution_claims.get(&identity)?.upgrade()
    }

    /// This runs with the journal publication driver held. A lost append reply
    /// can be retried by its original holder without giving a second holder a run.
    fn admit_original_progress(
        &mut self,
        identity: ProgramSupportObligationIdentity,
        next: Option<QueryOriginalOperationPosition>,
        expected: QueryOriginalOperationPosition,
        claim: &Arc<()>,
    ) -> Result<Option<QueryOriginalOperationPosition>, QueryObligationDenial> {
        use QueryOriginalOperationPosition::{Initial, Resolving, StoppedNoEffect};
        let current = self.original_position(identity)?;
        let active = self.active_original_execution_claim(identity);
        let same = active
            .as_ref()
            .is_some_and(|owner| Arc::ptr_eq(owner, claim));
        if active.is_some() && !same {
            return Err(QueryObligationDenial::ObligationSubjectMismatch);
        }
        match (current, next) {
            (Some(Initial), Some(Resolving)) => {
                self.original_execution_claims
                    .insert(identity, Arc::downgrade(claim));
            }
            (Some(Resolving), Some(Resolving | Initial | StoppedNoEffect)) if same => {}
            (Some(StoppedNoEffect), Some(StoppedNoEffect)) | (None, None) => {}
            // A closed live or readmitted original must have settled the
            // journal position it owns, even if no prior claim is still live.
            (Some(current), None) if current == expected => {}
            // The same owner can withdraw after its interrupted claim append
            // commits. It held Initial locally and could not enter the handler.
            (Some(Resolving), None) if same && expected == Initial => {}
            (Some(Initial), Some(Initial)) if same => {}
            (Some(Initial), None) if same && expected == Resolving => {}
            _ => return Err(QueryObligationDenial::ObligationSubjectMismatch),
        }
        Ok(current)
    }
}

#[cfg(test)]
mod tests;
