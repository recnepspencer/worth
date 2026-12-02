//! Managed work shares the existing serialized Query publication/admission owner.
use super::*;
use journal::*;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::ManagedRunObligationIdentity;
impl QueryObligationHistory {
    pub fn retain_managed_run(
        &self,
        request: &ExecutionRequest<'_, '_>,
        logical_run: &str,
        attempt: &str,
        product: Option<&worth_runtime_world::facade::ProductBranchObservation>,
        retention: worth_query_execution_runtime::facade::ports::ManagedRunRetention,
    ) -> Result<
        Option<(ManagedRunObligationIdentity, Option<QueryObligationDenial>)>,
        QueryObligationDenial,
    > {
        let Some(medium) = self.medium.get() else {
            return Ok(None);
        };
        let driver = self.lock_publication()?;
        driver.settle_staged(medium.as_ref(), request, false)?;
        driver.finish_single_pending(medium.as_ref(), request)?;
        let branch = product
            .map(|product| {
                let occurrence = product.lifecycle_incarnation();
                if self.is_branch_retired(occurrence.ordinal()) {
                    return Err(QueryObligationDenial::ObligationSubjectMismatch);
                }
                let owner = occurrence
                    .owner_identity()
                    .durable()
                    .ok_or(QueryObligationDenial::ForeignHome)?;
                Ok(
                    worth_foundational::facade::DurableProductBranchIncarnation::from_recorded(
                        owner,
                        occurrence.ordinal(),
                    ),
                )
            })
            .transpose()?;
        // The Retain rides in the run's first WAL member; its identity is the
        // position it takes after every frame staged before it.
        let position = self
            .state()
            .journal
            .as_ref()
            .ok_or(QueryObligationDenial::SupportUnavailable)?
            .prepared_ledger()?
            .position()
            .checked_add(1)
            .and_then(std::num::NonZeroU64::new)
            .ok_or(QueryObligationDenial::IdentityExhausted)?;
        let identity = ManagedRunObligationIdentity::from_recorded(medium.home(), position);
        let record = QueryManagedRunRecord::Retain(QueryManagedRunObligation {
            identity,
            logical_run: logical_run.to_owned(),
            original_attempt: attempt.to_owned(),
            attempt: attempt.to_owned(),
            posture: QueryManagedRunPosture::Active,
            original: None,
            recovery: None,
            cold_release: None,
        });
        let pending = driver
            .stage_scoped(medium.as_ref(), record, branch, request)
            .err();
        let pending = match retention {
            worth_query_execution_runtime::facade::ports::ManagedRunRetention::RidesWithCommit => {
                pending
            }
            // Publish the Home's stage now: the record is durable before the
            // run can act.
            worth_query_execution_runtime::facade::ports::ManagedRunRetention::DurableBeforeRun => {
                pending.or_else(|| driver.settle_staged(medium.as_ref(), request, true).err())
            }
        };
        Ok(Some((identity, pending)))
    }
    pub fn settle_managed_run_retention(
        &self,
        request: &ExecutionRequest<'_, '_>,
        identity: ManagedRunObligationIdentity,
    ) -> Result<bool, QueryObligationDenial> {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let driver = self.lock_publication()?;
        let settlement = driver
            .settle_staged(medium.as_ref(), request, false)
            .and_then(|()| driver.finish_single_pending(medium.as_ref(), request));
        let retained = self
            .prepared_managed_run_obligations()?
            .iter()
            .any(|row| row.identity == identity);
        match settlement {
            Ok(()) | Err(QueryObligationDenial::PublicationNoEffect) => Ok(retained),
            Err(cause) => Err(cause),
        }
    }
    /// Managed runs this Home holds. An observation reports only durable
    /// rows: records still staged for the Home's next WAL member are
    /// published first, and a staged record joins the view only once its real
    /// receipt proves it committed, so every run observed active survives a
    /// crash. It takes no publication driver, so a caller holding one may
    /// observe.
    pub fn managed_run_obligations(&self) -> Vec<QueryManagedRunObligation> {
        let staged = self
            .state()
            .journal
            .as_ref()
            .is_some_and(|journal| !journal.staged.is_empty());
        let medium = self.medium.get();
        if staged && let Some(medium) = medium {
            medium.publish_staged();
        }
        let state = self.state();
        let Some(journal) = state.journal.as_ref() else {
            return Vec::new();
        };
        journal
            .durable_ledger(|frame| {
                medium.is_some_and(|medium| medium.staged_publication_committed(frame))
            })
            .managed_runs()
            .cloned()
            .collect()
    }
    pub fn record_managed_run_handoff(
        &self,
        request: &ExecutionRequest<'_, '_>,
        identity: ManagedRunObligationIdentity,
        posture: QueryManagedRunPosture,
        attempt: &str,
    ) -> Result<(), QueryObligationDenial> {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let driver = self.lock_publication()?;
        driver.settle_staged(medium.as_ref(), request, false)?;
        driver.finish_single_pending(medium.as_ref(), request)?;
        let rows = self.prepared_managed_run_obligations()?;
        let Some(row) = rows.iter().find(|row| row.identity == identity) else {
            // The original local carrier can outlive acknowledged logical disposal.
            return Ok(());
        };
        // A run that completed and released everything cleanly, with no
        // recorded failure or cold release, has nothing left to report: its
        // release record discharges it in the same publication, so the
        // ledger holds only runs that are live or have something to report.
        let discharge =
            posture.completed_cleanly() && row.recovery.is_none() && row.cold_release.is_none();
        if row.posture != posture || row.attempt != attempt {
            driver.stage(
                medium.as_ref(),
                QueryManagedRunRecord::Handoff {
                    identity,
                    posture,
                    attempt: attempt.to_owned(),
                },
                request,
            )?;
        }
        if discharge {
            driver.stage(
                medium.as_ref(),
                QueryManagedRunRecord::Discharge { identity },
                request,
            )?;
        }
        Ok(())
    }
    pub fn associate_managed_run_original(
        &self,
        request: &ExecutionRequest<'_, '_>,
        identity: ManagedRunObligationIdentity,
        original: QueryManagedCleanupOriginal,
    ) -> Result<(), QueryObligationDenial> {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let driver = self.lock_publication()?;
        driver.settle_staged(medium.as_ref(), request, false)?;
        driver.finish_single_pending(medium.as_ref(), request)?;
        let rows = self.prepared_managed_run_obligations()?;
        let Some(row) = rows.iter().find(|row| row.identity == identity) else {
            return Ok(());
        };
        if row.original == Some(original) {
            return Ok(());
        }
        driver.stage(
            medium.as_ref(),
            QueryManagedRunRecord::Original { identity, original },
            request,
        )
    }
    pub fn associate_managed_run_recovery(
        &self,
        request: &ExecutionRequest<'_, '_>,
        identity: ManagedRunObligationIdentity,
        cause: QueryManagedRunRecovery,
    ) -> Result<(), QueryObligationDenial> {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let driver = self.lock_publication()?;
        driver.settle_staged(medium.as_ref(), request, false)?;
        driver.finish_single_pending(medium.as_ref(), request)?;
        let rows = self.prepared_managed_run_obligations()?;
        let Some(row) = rows.iter().find(|row| row.identity == identity) else {
            return Ok(());
        };
        if row.recovery == Some(cause) {
            return Ok(());
        }
        driver.stage(
            medium.as_ref(),
            QueryManagedRunRecord::Recovery { identity, cause },
            request,
        )
    }
    pub fn preflight_managed_run_close(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        let Some(medium) = self.medium.get() else {
            return Ok(());
        };
        self.lock_publication()?
            .finish_pending(medium.as_ref(), request)?;
        if let Some(row) = self
            .managed_run_obligations()
            .iter()
            .find(|row| !row.released())
        {
            return Err(QueryObligationDenial::ManagedRunPending {
                identity: row.identity,
            });
        }
        Ok(())
    }
    pub fn discharge_managed_run(
        &self,
        request: &ExecutionRequest<'_, '_>,
        identity: ManagedRunObligationIdentity,
    ) -> Result<(), QueryObligationDenial> {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        if identity.home() != medium.home() {
            return Err(QueryObligationDenial::ForeignHome);
        }
        let driver = self.lock_publication()?;
        let known = self
            .managed_run_obligations()
            .iter()
            .any(|row| row.identity == identity);
        driver.finish_pending(medium.as_ref(), request)?;
        if !self
            .managed_run_obligations()
            .iter()
            .any(|row| row.identity == identity)
        {
            return if known {
                Ok(())
            } else {
                Err(QueryObligationDenial::UnknownObligation)
            };
        }
        driver.publish(
            medium.as_ref(),
            QueryManagedRunRecord::Discharge { identity },
            request,
        )
    }
}
