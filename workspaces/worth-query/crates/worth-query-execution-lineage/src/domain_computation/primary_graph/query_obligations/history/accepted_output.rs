//! Lifecycle records use the one serialized Query publisher.
use super::journal_publication::QueryObligationPublication;
use super::*;
use journal::*;
use worth_execution::ExecutionRequest;
use worth_query_execution_obligations::facade::ledger_inspect;

impl QueryObligationHistory {
    pub fn record_accepted_output(
        &self,
        request: &ExecutionRequest<'_, '_>,
        row: QueryAcceptedOutputRecord,
    ) -> Result<(), QueryObligationDenial> {
        let Some(medium) = self.medium.get() else {
            return Ok(());
        };
        let driver = self.lock_publication()?;
        // Drain any prior interrupted publication first: if an earlier stopped
        // caller proved no-effect, `finish_pending` has already acknowledged it
        // and cleared `journal.pending`, so this healthy caller can proceed to
        // publish `row`.
        match driver.finish_pending(medium.as_ref(), request) {
            Ok(()) | Err(QueryObligationDenial::PublicationNoEffect) => {}
            Err(cause) => return Err(cause),
        }
        let row = externalize(medium.as_ref(), request, vec![row])?
            .pop()
            .expect("one retained output");
        if self.state().journal.as_ref().is_some_and(|journal| {
            ledger_inspect::output(&journal.ledger)
                .accepted
                .get(&(
                    row.branch.clone(),
                    row.producer.clone(),
                    row.scope,
                    row.partition,
                ))
                .is_some_and(|existing| {
                    existing == &row
                        || (existing.commit.owner().home() == row.commit.owner().home()
                            && existing.commit.ordinal() > row.commit.ordinal())
                })
        }) {
            return driver.reconcile_accepted_output_blobs(request);
        }
        driver.publish(medium.as_ref(), row, request)?;
        driver.reconcile_accepted_output_blobs(request)
    }
    /// Commit one original World publication's accepted rows in one frame.
    pub fn record_accepted_output_group(
        &self,
        request: &ExecutionRequest<'_, '_>,
        rows: Vec<QueryAcceptedOutputRecord>,
    ) -> Result<(), QueryObligationDenial> {
        if self.medium.get().is_none() {
            return Ok(());
        }
        let driver = self.lock_publication()?;
        self.record_accepted_output_group_with(&driver, request, rows)
    }

    /// Commit one original World publication's accepted rows under an already-held
    /// publication driver lock.
    pub fn record_accepted_output_group_with(
        &self,
        driver: &QueryObligationPublication<'_>,
        request: &ExecutionRequest<'_, '_>,
        rows: Vec<QueryAcceptedOutputRecord>,
    ) -> Result<(), QueryObligationDenial> {
        if !std::ptr::eq(driver.history(), self) {
            return Err(QueryObligationDenial::SupportUnavailable);
        }
        let Some(medium) = self.medium.get() else {
            return Ok(());
        };
        match driver.finish_pending(medium.as_ref(), request) {
            Ok(()) | Err(QueryObligationDenial::PublicationNoEffect) => {}
            Err(cause) => return Err(cause),
        }
        let rows = externalize(medium.as_ref(), request, rows)?;
        let already_known = self.state().journal.as_ref().is_some_and(|journal| {
            let output = ledger_inspect::output(&journal.ledger);
            !rows.is_empty()
                && !output.prepared_settlements.contains_key(&rows[0].commit)
                && rows.iter().all(|row| {
                    output
                        .accepted
                        .get(&(
                            row.branch.clone(),
                            row.producer.clone(),
                            row.scope,
                            row.partition,
                        ))
                        .is_some_and(|existing| {
                            existing == row
                                || (existing.commit.owner() == row.commit.owner()
                                    && existing.commit.ordinal() > row.commit.ordinal())
                        })
                })
        });
        if already_known {
            return driver.reconcile_accepted_output_blobs(request);
        }
        driver.publish(
            medium.as_ref(),
            QueryObligationRecord::AcceptedOutputGroup(rows),
            request,
        )?;
        driver.reconcile_accepted_output_blobs(request)
    }

    /// Persist the whole group's recovery material before its World movement.
    /// The records become eligible only against the matching durable World
    /// occurrence. They do not supersede any original accepted output yet.
    pub fn record_prepared_settlement_outputs(
        &self,
        request: &ExecutionRequest<'_, '_>,
        rows: Vec<QueryAcceptedOutputRecord>,
    ) -> Result<(), QueryObligationDenial> {
        if rows.is_empty() {
            return Ok(());
        }
        let driver = self.lock_publication()?;
        self.record_prepared_settlement_outputs_with(&driver, request, rows)
    }

    /// Persist prepared settlement recovery rows under an already-held
    /// publication driver lock.
    pub fn record_prepared_settlement_outputs_with(
        &self,
        driver: &QueryObligationPublication<'_>,
        request: &ExecutionRequest<'_, '_>,
        rows: Vec<QueryAcceptedOutputRecord>,
    ) -> Result<(), QueryObligationDenial> {
        if !std::ptr::eq(driver.history(), self) {
            return Err(QueryObligationDenial::SupportUnavailable);
        }
        if rows.is_empty() {
            return Ok(());
        }
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        driver.settle_branch_prefix(request)?;
        let rows = externalize(medium.as_ref(), request, rows)?;
        driver.publish(
            medium.as_ref(),
            QueryObligationRecord::PreparedSettlementOutputs(rows),
            request,
        )
    }

    /// Clear recovery custody after World proves the original was released.
    pub fn discharge_prepared_settlement_outputs(
        &self,
        request: &ExecutionRequest<'_, '_>,
        original: &worth_runtime_world::facade::WorldReleasedOriginal,
    ) -> Result<(), QueryObligationDenial> {
        let Some(commit) = original.reserved_commit_identity().and_then(|commit| {
            Some(
                worth_foundational::facade::DurableCompositeCommitIdentity::from_recorded(
                    commit.owner_identity().durable()?,
                    commit.ordinal(),
                ),
            )
        }) else {
            return Ok(());
        };
        let is_prepared = || {
            self.state().journal.as_ref().is_some_and(|journal| {
                ledger_inspect::output(&journal.ledger)
                    .prepared_settlements
                    .contains_key(&commit)
            })
        };
        if !is_prepared() {
            return Ok(());
        }
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        let driver = self.lock_publication()?;
        match driver.finish_pending(medium.as_ref(), request) {
            Ok(()) | Err(QueryObligationDenial::PublicationNoEffect) => {}
            Err(cause) => return Err(cause),
        }
        if is_prepared() {
            driver.publish(
                medium.as_ref(),
                QueryObligationRecord::DischargedSettlementOutputs(commit),
                request,
            )?;
        }
        driver.reconcile_accepted_output_blobs(request)
    }

    pub fn prepared_settlement_outputs(&self) -> Vec<Vec<QueryAcceptedOutputReference>> {
        self.state()
            .journal
            .as_ref()
            .map(|journal| {
                ledger_inspect::output(&journal.ledger)
                    .prepared_settlements
                    .values()
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn accepted_outputs(&self) -> Vec<QueryAcceptedOutputReference> {
        self.state()
            .journal
            .as_ref()
            .map(|journal| {
                ledger_inspect::output(&journal.ledger)
                    .accepted
                    .values()
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Read one retained output from the Store's selected blob membership.
    pub fn open_accepted_output(
        &self,
        request: &ExecutionRequest<'_, '_>,
        row: QueryAcceptedOutputReference,
    ) -> Result<QueryAcceptedOutputRecord, QueryObligationDenial> {
        let medium = self
            .medium
            .get()
            .ok_or(QueryObligationDenial::SupportUnavailable)?;
        row.try_map_payload(|blob| medium.read_output_blob(request, blob))
    }
}

impl QueryObligationPublication<'_> {
    /// Reconcile only after the previous publication settled or the complete
    /// durable journal has folded during cold admission.
    pub fn reconcile_accepted_output_blobs(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        let Some(medium) = self.history().medium.get() else {
            return Ok(());
        };
        let retained = {
            let state = self.history().state();
            let journal = state
                .journal
                .as_ref()
                .ok_or(QueryObligationDenial::SupportUnavailable)?;
            if journal.pending.is_some() || !journal.staged.is_empty() {
                return Err(QueryObligationDenial::PublicationPending);
            }
            journal.ledger.output_blob_references()
        };
        medium.reconcile_output_blobs(request, &retained)
    }
}

fn externalize(
    medium: &dyn QueryObligationsMedium,
    request: &ExecutionRequest<'_, '_>,
    rows: Vec<QueryAcceptedOutputRecord>,
) -> Result<Vec<QueryAcceptedOutputReference>, QueryObligationDenial> {
    let mut payloads = Vec::with_capacity(rows.len());
    let rows = rows
        .into_iter()
        .map(|row| {
            row.try_map_payload(|bytes| {
                payloads.push(bytes);
                Ok(())
            })
        })
        .collect::<Result<Vec<_>, QueryObligationDenial>>()?;
    let blobs = medium.retain_output_blobs(request, payloads)?;
    if rows.len() != blobs.len() {
        return Err(QueryObligationDenial::ObligationSubjectMismatch);
    }
    rows.into_iter()
        .zip(blobs)
        .map(|(row, blob)| row.try_map_payload(|()| Ok(blob)))
        .collect()
}
