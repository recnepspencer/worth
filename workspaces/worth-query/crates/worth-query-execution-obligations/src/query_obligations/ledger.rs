//! Fold acknowledged identities and statuses; counts are derived membership.
use super::*;
#[derive(Clone, Debug)]
pub struct QueryObligationLedger {
    home: HomeIdentity,
    position: u64,
    digest: [u8; 32],
    payload_digest: [u8; 32],
    publication_generation: u64,
    branch_custody: super::branch_custody::BranchCustody,
    /// Set only by the cold fold that ends an incarnation: the last position
    /// that incarnation retained. Never durable.
    pub(super) cold_fence: Option<u64>,
    pub(super) cleanup: managed_cleanup::fold::ManagedCleanupFold,
    pub(super) conditional: BTreeMap<[u8; 32], QueryConditionalDecision>,
    /// Every managed run the Home still holds, which grows with its work. A
    /// persistent map, so an observation that folds staged frames onto a copy
    /// of the ledger shares it instead of copying it.
    pub(super) runs: im::OrdMap<
        worth_foundational::facade::ManagedRunObligationIdentity,
        QueryManagedRunObligation,
    >,
    pub(super) owned_async: BTreeMap<
        worth_foundational::facade::OwnedAsyncObligationIdentity,
        QueryOwnedAsyncObligation,
    >,
    pub(super) resources:
        BTreeMap<worth_foundational::facade::OwnedAsyncObligationIdentity, QueryResourceObligation>,
    pub(super) adoption: adoption::fold::AdoptionFold,
    pub(super) output: output_custody::fold::OutputCustodyFold,
    pub(super) original_operations:
        BTreeMap<ProgramSupportObligationIdentity, QueryOriginalOperationObligation>,
    statuses: BTreeMap<CanonicalDigestId, ProgramSupportStatus>,
    obligations: BTreeMap<ProgramSupportObligationIdentity, QueryProgramSupportObligation>,
}
impl QueryObligationLedger {
    pub fn empty(home: HomeIdentity) -> Self {
        Self {
            home,
            position: 0,
            digest: [0; 32],
            payload_digest: [0; 32],
            publication_generation: 0,
            branch_custody: Default::default(),
            cold_fence: None,
            cleanup: managed_cleanup::fold::ManagedCleanupFold::default(),
            conditional: BTreeMap::new(),
            runs: im::OrdMap::new(),
            owned_async: BTreeMap::new(),
            resources: BTreeMap::new(),
            adoption: adoption::fold::AdoptionFold::default(),
            output: output_custody::fold::OutputCustodyFold::default(),
            original_operations: BTreeMap::new(),
            statuses: BTreeMap::new(),
            obligations: BTreeMap::new(),
        }
    }
    pub const fn position(&self) -> u64 {
        self.position
    }
    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub const fn payload_digest(&self) -> [u8; 32] {
        self.payload_digest
    }
    pub const fn publication_generation(&self) -> u64 {
        self.publication_generation
    }
    pub const fn home(&self) -> HomeIdentity {
        self.home
    }

    pub fn status(&self, revision: &CanonicalDigestId) -> Option<ProgramSupportStatus> {
        self.statuses.get(revision).copied()
    }
    pub fn statuses(&self) -> impl Iterator<Item = (&CanonicalDigestId, &ProgramSupportStatus)> {
        self.statuses.iter()
    }
    pub fn obligations(&self) -> impl Iterator<Item = &QueryProgramSupportObligation> {
        self.obligations.values()
    }
    pub fn counts(&self, revision: &CanonicalDigestId) -> (usize, usize) {
        let (interpretations, custody) = self
            .obligations
            .values()
            .filter(|row| row.source == *revision || row.target == *revision)
            .fold((0, 0), |(interpretations, custody), row| match row.kind {
                ProgramSupportObligationKind::OriginalInterpretation => {
                    (interpretations + 1, custody)
                }
                ProgramSupportObligationKind::BranchAdoption => (interpretations, custody + 1),
            });
        (
            interpretations,
            custody
                + self.output.count(revision)
                + self.adoption.count(revision)
                + self
                    .original_operations
                    .values()
                    .filter(|row| row.data.revision == *revision.bytes())
                    .count(),
        )
    }
    /// Descriptive membership of a prepared change, never publication authority.
    pub fn record_mentions_revision(
        &self,
        record: &QueryObligationRecord,
        revision: &CanonicalDigestId,
    ) -> bool {
        match record {
            QueryObligationRecord::OriginalOperation(record) => {
                return match record {
                    QueryOriginalOperationRecord::Retain(row) => {
                        row.data.revision == *revision.bytes()
                    }
                    QueryOriginalOperationRecord::Advance { identity, .. }
                    | QueryOriginalOperationRecord::Discharge { identity } => self
                        .original_operations
                        .get(identity)
                        .is_some_and(|row| row.data.revision == *revision.bytes()),
                }
            }
            QueryObligationRecord::Adoption(record) => {
                return self.adoption.mentions(record, revision)
            }
            QueryObligationRecord::AcceptedOutput(_)
            | QueryObligationRecord::AcceptedOutputGroup(_)
            | QueryObligationRecord::PreparedSettlementOutputs(_)
            | QueryObligationRecord::DischargedSettlementOutputs(_)
            | QueryObligationRecord::ColdRelease(_)
            | QueryObligationRecord::Resource(_)
            | QueryObligationRecord::OwnedAsync(_)
            | QueryObligationRecord::ManagedRun(_)
            | QueryObligationRecord::ConditionalDecision(_) => return false,
            QueryObligationRecord::OutputSource(QueryOutputSourceRecord::Retain(row)) => {
                return row.revision == *revision
            }
            QueryObligationRecord::OutputSource(
                QueryOutputSourceRecord::Discharge { commit }
                | QueryOutputSourceRecord::Bind { commit, .. },
            ) => {
                return self
                    .output
                    .sources
                    .get(commit)
                    .is_some_and(|row| row.revision == *revision)
            }
            QueryObligationRecord::OutputDemand(QueryOutputDemandRecord::Retain(row)) => {
                return row.revision == *revision
            }
            QueryObligationRecord::OutputDemand(
                QueryOutputDemandRecord::Discharge { acquire_position }
                | QueryOutputDemandRecord::DomainDenied {
                    acquire_position, ..
                }
                | QueryOutputDemandRecord::Links {
                    acquire_position, ..
                },
            ) => {
                return self
                    .output
                    .demands
                    .get(acquire_position)
                    .is_some_and(|row| row.revision == *revision)
            }
            QueryObligationRecord::ProgramSupport(_) | QueryObligationRecord::ManagedCleanup(_) => {
            }
        }
        let QueryObligationRecord::ProgramSupport(record) = record else {
            return false;
        };
        match record {
            QueryProgramSupportRecord::Install { revision: affected }
            | QueryProgramSupportRecord::Status {
                revision: affected, ..
            } => affected == revision,
            QueryProgramSupportRecord::Acquire(row) => {
                row.source == *revision || row.target == *revision
            }
            QueryProgramSupportRecord::Release { identity } => self
                .obligations
                .get(identity)
                .is_some_and(|row| row.source == *revision || row.target == *revision),
        }
    }
    /// Preflight returns descriptive bytes only. It changes no admitted state.
    pub fn prepare(
        &self,
        record: impl Into<QueryObligationRecord>,
        generations: &mut QueryObligationPublicationGenerations,
    ) -> Result<QueryObligationFrame, QueryObligationDenial> {
        self.prepare_scoped(record.into(), None, generations)
    }

    pub fn prepare_scoped(
        &self,
        record: QueryObligationRecord,
        branch: Option<DurableProductBranchIncarnation>,
        generations: &mut QueryObligationPublicationGenerations,
    ) -> Result<QueryObligationFrame, QueryObligationDenial> {
        if let QueryObligationRecord::ColdRelease(release) = &record
            && self.cold_fence != Some(release.fence())
        {
            return Err(QueryObligationDenial::IncarnationNotEnded);
        }
        self.validate(
            &record,
            self.position
                .checked_add(1)
                .ok_or(QueryObligationDenial::IdentityExhausted)?,
        )?;
        super::branch_custody::validate_scope(self.home, &record, branch)?;
        let generation = generations.allocate(self)?;
        let frame = super::codec::encode(
            self.home,
            self.position + 1,
            self.digest,
            generation,
            record,
            branch,
        );
        if frame.bytes().len() as u64 > QUERY_OBLIGATION_FRAME_MAX_BYTES {
            return Err(QueryObligationDenial::MalformedFrame);
        }
        Ok(frame)
    }
    /// Readmission never treats matching content as live publication authority.
    pub fn readmit(&mut self, frame: QueryObligationFrame) -> Result<(), QueryObligationDenial> {
        use QueryObligationDenial as Denial;
        if frame.home != self.home {
            return Err(Denial::ForeignHome);
        }
        if self.position.checked_add(1) != Some(frame.position) || self.digest != frame.predecessor
        {
            return Err(Denial::PrefixMismatch);
        }
        if frame.generation.get() <= self.publication_generation {
            return Err(Denial::PublicationGenerationMismatch);
        }
        self.validate(&frame.record, frame.position)?;
        super::branch_custody::validate_scope(self.home, &frame.record, frame.branch)?;
        self.branch_custody.apply(&frame);
        let payload_digest = frame.payload_digest();
        match frame.record {
            QueryObligationRecord::ColdRelease(release) => self.apply_cold_release(release),
            QueryObligationRecord::OriginalOperation(record) => {
                self.apply_original_operation(record)
            }
            QueryObligationRecord::Resource(record) => self.apply_resource(record),
            QueryObligationRecord::OwnedAsync(record) => self.apply_owned_async(record),
            QueryObligationRecord::ManagedRun(record) => self.apply_managed_run(record),
            QueryObligationRecord::ConditionalDecision(record) => self.apply_conditional(record),
            QueryObligationRecord::Adoption(record) => self.adoption.apply(record),
            QueryObligationRecord::AcceptedOutput(row) => self.output.apply_accepted(row),
            QueryObligationRecord::AcceptedOutputGroup(rows) => {
                self.output.apply_accepted_group(rows);
            }
            QueryObligationRecord::DischargedSettlementOutputs(commit) => {
                self.output.discharge_settlement(commit);
            }
            QueryObligationRecord::PreparedSettlementOutputs(rows) => {
                self.output
                    .prepared_settlements
                    .insert(rows[0].commit, rows);
            }
            QueryObligationRecord::ProgramSupport(record) => self.apply_support(record),
            QueryObligationRecord::ManagedCleanup(record) => self.cleanup.apply(record),
            QueryObligationRecord::OutputSource(record) => self.output.apply_source(record),
            QueryObligationRecord::OutputDemand(record) => self.output.apply_demand(record),
        }
        self.position = frame.position;
        self.digest = frame.digest;
        self.payload_digest = payload_digest;
        self.publication_generation = frame.generation.get();
        Ok(())
    }

    /// Check the selected occurrence using the admitted and proven staged rows.
    pub fn has_open_branch_obligations(
        &self,
        branch: DurableProductBranchIncarnation,
        pending: Option<&QueryObligationFrame>,
        staged: &[QueryObligationFrame],
        committed: impl Fn(&QueryObligationFrame) -> bool,
        run_released: impl Fn(&QueryManagedRunObligation) -> bool,
    ) -> bool {
        self.branch_custody
            .is_open(branch, pending, staged, committed, |identity, staged| {
                staged
                    .or_else(|| self.runs.get(&identity))
                    .is_some_and(&run_released)
            })
    }

    pub fn owns_original_operation(
        &self,
        identity: ProgramSupportObligationIdentity,
        branch: DurableProductBranchIncarnation,
        pending: Option<&QueryObligationFrame>,
    ) -> bool {
        self.branch_custody.owns_original(identity, branch, pending)
    }

    fn validate(
        &self,
        record: &QueryObligationRecord,
        position: u64,
    ) -> Result<(), QueryObligationDenial> {
        match record {
            QueryObligationRecord::ColdRelease(release) => {
                self.validate_cold_release(release, position)
            }
            QueryObligationRecord::OriginalOperation(record) => {
                self.validate_original_operation(record, position)
            }
            QueryObligationRecord::Resource(record) => self.validate_resource(record, position),
            QueryObligationRecord::OwnedAsync(record) => {
                self.validate_owned_async(record, position)
            }
            QueryObligationRecord::ManagedRun(record) => {
                self.validate_managed_run(record, position)
            }
            QueryObligationRecord::ConditionalDecision(record) => self.validate_conditional(record),
            QueryObligationRecord::Adoption(record) => {
                self.adoption.validate(record, self.home)?;
                if let QueryAdoptionRecord::RetainBranch(row) = record {
                    for revision in [&row.source, &row.target] {
                        if self.status(revision) != Some(ProgramSupportStatus::Active) {
                            return Err(QueryObligationDenial::SupportUnavailable);
                        }
                    }
                }
                if let QueryAdoptionRecord::RetainStopped(row) = record {
                    for revision in std::iter::once(&row.target)
                        .chain(row.remaining.iter().map(|(_, _, source)| source))
                    {
                        if self.status(revision) != Some(ProgramSupportStatus::Active) {
                            return Err(QueryObligationDenial::SupportUnavailable);
                        }
                    }
                }
                Ok(())
            }
            QueryObligationRecord::AcceptedOutput(row) => {
                self.output.validate_accepted_single(row, self.home)
            }
            QueryObligationRecord::AcceptedOutputGroup(rows) => {
                self.output.validate_accepted_group(rows, self.home)
            }
            QueryObligationRecord::DischargedSettlementOutputs(commit) => self
                .output
                .validate_settlement_discharge(*commit, self.home),
            QueryObligationRecord::PreparedSettlementOutputs(rows) => {
                self.output.validate_accepted(rows, self.home)
            }
            QueryObligationRecord::ProgramSupport(record) => {
                self.validate_support(record, position)
            }
            QueryObligationRecord::ManagedCleanup(record) => {
                self.cleanup.validate(record, self.home, position)
            }
            QueryObligationRecord::OutputSource(record) => {
                self.output.validate_source(record, self.home)?;
                if let QueryOutputSourceRecord::Retain(row) = record
                    && self.status(&row.revision) != Some(ProgramSupportStatus::Active)
                {
                    return Err(QueryObligationDenial::SupportUnavailable);
                }
                Ok(())
            }
            QueryObligationRecord::OutputDemand(record) => {
                self.output.validate_demand(record, self.home, position)?;
                if let QueryOutputDemandRecord::Retain(row) = record {
                    match self.status(&row.revision) {
                        Some(ProgramSupportStatus::Active) => {}
                        Some(ProgramSupportStatus::Retiring)
                            if !row.performed_sources.is_empty() => {}
                        _ => return Err(QueryObligationDenial::SupportUnavailable),
                    }
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
#[path = "ledger/accepted_output_tests.rs"]
mod accepted_output_tests;
mod program_support;
