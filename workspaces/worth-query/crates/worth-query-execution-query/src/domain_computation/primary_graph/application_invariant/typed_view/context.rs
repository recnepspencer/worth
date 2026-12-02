use super::*;

impl<'borrow, 'runtime, Schema>
    WorthQueryApplicationInvariantScopePlanner<'borrow, 'runtime, Schema>
{
    pub fn lease_budget(
        &self,
    ) -> &'borrow dyn worth_relational::facade::runtime::CustomInvariantLeaseBudget {
        self.lease_budget
    }

    pub(crate) fn new(
        lower: &'borrow mut CustomInvariantScopePlanner<'runtime>,
        binding_identity: ApplicationSchemaBindingIdentity,
        content_fields: &'borrow super::super::content_fields::InvariantContentFields,
        lease_budget: &'borrow dyn worth_relational::facade::runtime::CustomInvariantLeaseBudget,
    ) -> Result<Self, WorthQueryInvariantAccessDenial> {
        let admission = ApplicationInvariantAdmissionAccess::planning(lower.read_budget())?;
        Ok(Self {
            lower,
            binding_identity,
            admission,
            reads: InvariantReadObservation::default(),
            content_fields,
            lease_budget,
            content_decode: super::super::super::value_decode::ValueDecodeState::admitted(
                content_fields.bindings.clone(),
            ),
            _schema: PhantomData,
        })
    }

    pub(crate) fn freeze_admission(
        &self,
    ) -> Result<std::sync::Arc<ApplicationInvariantAdmission>, WorthQueryInvariantAccessDenial>
    {
        self.admission.freeze(self.lower.read_budget())
    }

    /// Application field and business-structure acquisitions during preparation.
    /// Native private identity preparation is outside these observations.
    /// Observations grant no access and do not affect the rule's verdict.
    pub fn reads(&self) -> WorthQueryInvariantProjectionWork {
        self.reads.reads()
    }

    pub fn proposed(&self) -> WorthQueryApplicationInvariantReadView<'_, Schema> {
        WorthQueryApplicationInvariantReadView {
            aspects: self.lower.aspect_states(),
            relations: self.lower.relations(),
            touched_entities: self.lower.touched().direct_visible_entity_ids().to_vec(),
            proposal_affinity: self.lower.proposal_affinity(),
            binding_identity: self.binding_identity.clone(),
            admission: self.admission.clone(),
            posture: ViewPosture::Proposed,
            reads: &self.reads,
            content_fields: self.content_fields,
            content_decode: &self.content_decode,
            names: self.lower.proposed_names(),
            _schema: PhantomData,
        }
    }

    pub fn committed(&self) -> WorthQueryApplicationInvariantReadView<'_, Schema> {
        WorthQueryApplicationInvariantReadView {
            aspects: self.lower.committed_aspect_states(),
            relations: self.lower.committed_relations(),
            touched_entities: self.lower.touched().direct_visible_entity_ids().to_vec(),
            proposal_affinity: self.lower.proposal_affinity(),
            binding_identity: self.binding_identity.clone(),
            admission: self.admission.clone(),
            posture: ViewPosture::Committed,
            reads: &self.reads,
            content_fields: self.content_fields,
            content_decode: &self.content_decode,
            names: self.lower.committed_names(),
            _schema: PhantomData,
        }
    }
}

impl<'borrow, 'runtime, Schema> WorthQueryApplicationInvariantContext<'borrow, 'runtime, Schema> {
    pub fn lease_budget(
        &self,
    ) -> &'borrow dyn worth_relational::facade::runtime::CustomInvariantLeaseBudget {
        self.lease_budget
    }

    pub(crate) fn new(
        lower: &'borrow CustomInvariantExecutionContext<'runtime>,
        binding_identity: ApplicationSchemaBindingIdentity,
        admission: std::sync::Arc<ApplicationInvariantAdmission>,
        preparation_reads: WorthQueryInvariantProjectionWork,
        content_fields: &'borrow super::super::content_fields::InvariantContentFields,
        lease_budget: &'borrow dyn worth_relational::facade::runtime::CustomInvariantLeaseBudget,
    ) -> Self {
        Self {
            lower,
            binding_identity,
            admission: ApplicationInvariantAdmissionAccess::Evaluation(admission),
            reads: InvariantReadObservation::from_preparation(preparation_reads),
            content_fields,
            lease_budget,
            content_decode: super::super::super::value_decode::ValueDecodeState::admitted(
                content_fields.bindings.clone(),
            ),
            _schema: PhantomData,
        }
    }

    /// The trusted instant the operation under judgment was admitted at: the
    /// one reading of the Home's runtime time source that its handler also
    /// observes through `DecisionReader::admitted_at`, identical for every
    /// rule and worker. A commit no Query operation admitted (such as a raw
    /// platform transaction), or whose reading failed, refuses
    /// `SourceUnavailable`; a rule then decides fail-closed. Reading it
    /// charges no work.
    pub fn admitted_at(
        &self,
    ) -> Result<
        worth_foundational::facade::CanonicalTimestamp,
        worth_query_execution_contracts::facade::runtime_time::WorthQueryRuntimeTimeDenial,
    > {
        self.lower.admission_time().ok_or(
            worth_query_execution_contracts::facade::runtime_time::WorthQueryRuntimeTimeDenial::SourceUnavailable,
        )
    }

    /// How the commit under judgment holds its records: `Authored` by the
    /// one operation that admitted it, or a `BranchSettlement` (merge,
    /// cherry-pick, revert, or archived commit authored again) whose records
    /// may carry stamps their original operations wrote. A rule tying a
    /// record to its own operation's step, such as a stamp equal to
    /// `admitted_at`, judges only authored commits. Reading it charges no
    /// work.
    pub fn commit_origin(&self) -> worth_relational::facade::mvcc::RelationalCommitOrigin {
        self.lower.commit_origin()
    }

    /// Observed application preparation acquisitions plus evaluation acquisitions.
    /// Native private identity preparation is outside these observations.
    /// Each evaluation starts from the same immutable preparation observation;
    /// creating another view does not reset it. Counts do not affect the verdict.
    pub fn reads(&self) -> WorthQueryInvariantProjectionWork {
        self.reads.reads()
    }

    pub fn proposed(&self) -> WorthQueryApplicationInvariantReadView<'_, Schema> {
        WorthQueryApplicationInvariantReadView {
            aspects: self.lower.aspect_states(),
            relations: self.lower.relations(),
            touched_entities: self.lower.touched().direct_visible_entity_ids().to_vec(),
            proposal_affinity: self.lower.proposal_affinity(),
            binding_identity: self.binding_identity.clone(),
            admission: self.admission.clone(),
            posture: ViewPosture::Proposed,
            reads: &self.reads,
            content_fields: self.content_fields,
            content_decode: &self.content_decode,
            names: self.lower.proposed_names(),
            _schema: PhantomData,
        }
    }

    pub fn committed(&self) -> WorthQueryApplicationInvariantReadView<'_, Schema> {
        WorthQueryApplicationInvariantReadView {
            aspects: self.lower.committed_aspect_states(),
            relations: self.lower.committed_relations(),
            touched_entities: self.lower.touched().direct_visible_entity_ids().to_vec(),
            proposal_affinity: self.lower.proposal_affinity(),
            binding_identity: self.binding_identity.clone(),
            admission: self.admission.clone(),
            posture: ViewPosture::Committed,
            reads: &self.reads,
            content_fields: self.content_fields,
            content_decode: &self.content_decode,
            names: self.lower.committed_names(),
            _schema: PhantomData,
        }
    }
}
