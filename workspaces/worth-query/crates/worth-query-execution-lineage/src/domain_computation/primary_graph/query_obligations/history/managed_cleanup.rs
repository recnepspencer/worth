//! Cleanup publication uses the existing serialized Query history owner.
use super::*;
use journal::*;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::ManagedCleanupObligationIdentity;

pub struct ManagedCleanupPublication {
    history: Arc<QueryObligationHistory>,
    identity: ManagedCleanupObligationIdentity,
    pub pending_denial: Option<QueryObligationDenial>,
}
impl ManagedCleanupPublication {
    pub fn finish_retention(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        let medium = self
            .history
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let settlement = self
            .history
            .lock_publication()?
            .finish_pending(medium.as_ref(), request);
        self.admit_retention_settlement(settlement)
    }
    fn admit_retention_settlement(
        &mut self,
        settlement: Result<(), QueryObligationDenial>,
    ) -> Result<(), QueryObligationDenial> {
        let retained = self
            .history
            .managed_cleanup_obligations()
            .iter()
            .any(|row| row.identity == self.identity);
        // A shared release/failure publication's no-effect cannot revoke an
        // already acknowledged Retain. Only that Retain's own no-effect,
        // with its row absent, permits replacement of this identity.
        match settlement {
            Err(QueryObligationDenial::PublicationNoEffect) if retained => {}
            other => other?,
        }
        if !retained {
            return Err(QueryObligationDenial::UnknownObligation);
        }
        self.pending_denial = None;
        Ok(())
    }
    pub fn identity(&self) -> ManagedCleanupObligationIdentity {
        self.identity
    }
    pub fn record_failure(
        &self,
        request: &ExecutionRequest<'_, '_>,
        failure: &crate::domain_computation::WorthQueryMutationCleanupFailure,
    ) -> Result<(), QueryObligationDenial> {
        let medium = self
            .history
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let driver = self.history.lock_publication()?;
        driver.finish_pending(medium.as_ref(), request)?;
        let rows = self.history.managed_cleanup_obligations();
        let row = rows
            .iter()
            .find(|row| row.identity == self.identity)
            .ok_or(QueryObligationDenial::UnknownObligation)?;
        if row.run != failure.run_identity() {
            return Err(QueryObligationDenial::ObligationSubjectMismatch);
        }
        if row.failure == failure.kind() {
            return Ok(());
        }
        driver.publish(
            medium.as_ref(),
            QueryManagedCleanupRecord::Failed {
                identity: self.identity,
                failure: failure.kind(),
            },
            request,
        )
    }
    pub fn record_release(
        &self,
        request: &ExecutionRequest<'_, '_>,
        native: &crate::domain_computation::WorthQueryDirectRunCleanupReceipt,
    ) -> Result<(), QueryObligationDenial> {
        let inspection = native.inspection();
        if !inspection.resources_released()
            || inspection.provider_work().provider_retained_bytes() != 0
        {
            return Err(QueryObligationDenial::CleanupReleaseUnrecorded {
                identity: self.identity,
            });
        }
        let medium = self
            .history
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let driver = self.history.lock_publication()?;
        driver.finish_pending(medium.as_ref(), request)?;
        {
            let state = self.history.state();
            let row = state
                .journal
                .as_ref()
                .and_then(|journal| {
                    journal
                        .ledger
                        .managed_cleanup()
                        .find(|row| row.identity == self.identity)
                })
                .ok_or(QueryObligationDenial::UnknownObligation)?;
            if row.run != inspection.run_identity() {
                return Err(QueryObligationDenial::ObligationSubjectMismatch);
            }
            if row.release.is_some() {
                return Ok(());
            }
        }
        driver.publish(
            medium.as_ref(),
            QueryManagedCleanupRecord::Released {
                identity: self.identity,
                release: QueryManagedCleanupRelease {
                    terminal: inspection.terminal(),
                    disposition: inspection.disposition(),
                },
            },
            request,
        )
    }
}
impl QueryObligationHistory {
    pub fn retain_managed_cleanup(
        self: &Arc<Self>,
        request: &ExecutionRequest<'_, '_>,
        failure: &crate::domain_computation::WorthQueryMutationCleanupFailure,
        original: Option<QueryManagedCleanupOriginal>,
        branch: Option<worth_runtime_world::facade::ProductBranchIncarnation>,
    ) -> Result<Option<ManagedCleanupPublication>, QueryObligationDenial> {
        let Some(medium) = self.medium.get() else {
            return Ok(None);
        };
        let driver = self.lock_publication()?;
        driver.finish_pending(medium.as_ref(), request)?;
        let branch = branch
            .map(|branch| {
                if self.is_branch_retired(branch.ordinal()) {
                    return Err(QueryObligationDenial::ObligationSubjectMismatch);
                }
                let owner = branch
                    .owner_identity()
                    .durable()
                    .ok_or(QueryObligationDenial::ForeignHome)?;
                Ok(
                    worth_foundational::facade::DurableProductBranchIncarnation::from_recorded(
                        owner,
                        branch.ordinal(),
                    ),
                )
            })
            .transpose()?;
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
            let identity = ManagedCleanupObligationIdentity::from_recorded(medium.home(), position);
            journal.prepare_scoped(
                QueryManagedCleanupRecord::Retain(QueryManagedCleanupObligation {
                    identity,
                    run: failure.run_identity().to_owned(),
                    failure: failure.kind(),
                    original,
                    release: None,
                    cold_release: None,
                }),
                branch,
            )?;
            identity
        };
        let pending_denial = driver.finish_pending(medium.as_ref(), request).err();
        if pending_denial == Some(QueryObligationDenial::PublicationNoEffect) {
            return Err(QueryObligationDenial::PublicationNoEffect);
        }
        Ok(Some(ManagedCleanupPublication {
            history: Arc::clone(self),
            identity,
            pending_denial,
        }))
    }

    pub fn managed_cleanup_obligations(&self) -> Vec<QueryManagedCleanupObligation> {
        self.state()
            .journal
            .as_ref()
            .map(|journal| journal.ledger.managed_cleanup().cloned().collect())
            .unwrap_or_default()
    }

    pub fn discharge_managed_cleanup(
        &self,
        request: &ExecutionRequest<'_, '_>,
        identity: ManagedCleanupObligationIdentity,
    ) -> Result<(), QueryObligationDenial> {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        if identity.home() != medium.home() {
            return Err(QueryObligationDenial::ForeignHome);
        }
        let driver = self.lock_publication()?;
        // Settling the last pending frame can remove this very subject. Capture
        // acknowledged membership before settlement, while holding its driver.
        let known_before_settlement = !self.managed_cleanup_is_discharged(identity);
        driver.finish_pending(medium.as_ref(), request)?;
        let decisions = self
            .conditional_decisions()
            .into_iter()
            .filter(|row| row.posture == QueryConditionalPosture::CleanupRequired(identity))
            .collect::<Vec<_>>();
        if self
            .managed_cleanup_obligations()
            .iter()
            .any(|row| row.identity == identity)
        {
            driver.publish(
                medium.as_ref(),
                QueryManagedCleanupRecord::Discharge { identity },
                request,
            )?;
        } else if decisions.is_empty() && !known_before_settlement {
            return Err(QueryObligationDenial::UnknownObligation);
        }
        // A retry after the shared discharge resumes only its remaining
        // conditional association. This disposes custody, never business fate.
        for row in decisions {
            driver.publish(
                medium.as_ref(),
                QueryConditionalDecisionRecord::Finish {
                    key: row.key,
                    intent: row.intent,
                },
                request,
            )?;
        }
        Ok(())
    }

    pub fn settle_managed_cleanup_discharge(
        &self,
        request: &ExecutionRequest<'_, '_>,
        identity: ManagedCleanupObligationIdentity,
    ) -> Result<bool, QueryObligationDenial> {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        self.lock_publication()?
            .finish_pending(medium.as_ref(), request)?;
        Ok(self.managed_cleanup_is_discharged(identity))
    }

    /// Only an original retained live owner may consume this absence as its
    /// acknowledged logical discharge; it is not fresh resource-release proof.
    pub fn managed_cleanup_is_discharged(
        &self,
        identity: ManagedCleanupObligationIdentity,
    ) -> bool {
        let state = self.state();
        let Some(journal) = &state.journal else {
            return false;
        };
        !journal
            .ledger
            .managed_cleanup()
            .any(|row| row.identity == identity)
            && !journal
                .ledger
                .conditional_decisions()
                .any(|row| row.posture == QueryConditionalPosture::CleanupRequired(identity))
    }

    pub fn preflight_managed_cleanup_close(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        self.flush_output_discharges(request)?;
        let Some(medium) = self.medium.get() else {
            return Ok(());
        };
        self.lock_publication()?
            .finish_pending(medium.as_ref(), request)?;
        if let Some(row) = self
            .managed_cleanup_obligations()
            .into_iter()
            .find(|row| !row.released())
        {
            return Err(QueryObligationDenial::CleanupReleaseUnrecorded {
                identity: row.identity,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
