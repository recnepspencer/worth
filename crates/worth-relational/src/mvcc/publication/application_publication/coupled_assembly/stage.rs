//! Later authored stages apply over the candidate under the authored writer.

use super::*;
use crate::publication::data::AuthoredRetirementRefusal as Cause;
use crate::transactions::data::primitives::WorkerIntentBatch;

impl RelationalAuthoredCoupledCandidate<'_> {
    /// The source Native admitted for the next authored stage, if one remains.
    pub fn next_authored_stage(&self) -> Option<crate::identity::data::EntityId> {
        self.binding.owners.stages().get(self.stages.len()).copied()
    }

    /// Check that the committed basis used to discover authored stages is current.
    pub fn require_current_discovery_basis(&self) -> Result<(), TransactionCommitError> {
        Ok(self.transaction.ensure_current_basis(self.runtime)?)
    }

    /// Readmit a discovered authored source against this round's committed
    /// basis. Discovery may follow appends, but cannot replace pending writers.
    pub fn admit_next_authored_stage(
        &mut self,
        runtime: &crate::runtime::RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        source: crate::identity::data::EntityId,
    ) -> Result<(), TransactionCommitError> {
        self.require_current_discovery_basis()?;
        if !self.discovers_authored_stages || self.next_authored_stage().is_some() {
            return Err(part::reject(Cause::UnadmittedAuthoredStage, source));
        }
        if Arc::get_mut(self.binding).is_none() {
            *self.binding = Arc::new(BoundAuthoredCoupling {
                owners: self.binding.owners.clone(),
                installed: self.binding.installed.clone(),
                applied: Default::default(),
                completed: Default::default(),
                retirement_admission: self.binding.retirement_admission.clone(),
            });
        }
        let round = Arc::get_mut(self.binding).expect("round owns its expanded roster");
        match super::super::AuthoredPublicationReads::new(runtime.into())
            .extend_authored_stage_owners(execution, &round.installed, &mut round.owners, &[source])
        {
            Ok(()) => Ok(()),
            Err(denial) => {
                // A caller which drops the denial still cannot seal this round.
                self.late_admission_failed = true;
                Err(denial)
            }
        }
    }

    /// Apply the next admitted authored stage's own commands over the current
    /// candidate pin. Stages apply once each, in the admitted authored roster
    /// order, including after producer parts. The complete envelope retains
    /// final decision-support qualification at its Query owner.
    pub fn append_authored_stage(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        source: crate::identity::data::EntityId,
        content: &crate::content::RelationalContentAttachments,
        batches: Vec<WorkerIntentBatch>,
    ) -> Result<(), RelationalCoupledAssemblyFailure> {
        self.append_authored_stage_outputs(execution, source, content, batches, Vec::new(), None)
    }

    /// Plain authored correspondence is resolved from the same actual suffix
    /// allocation as its commands. It grants no producer or lifetime custody.
    /// The stage's naming plan is rescoped with its commands (`part_naming`).
    pub fn append_authored_stage_outputs(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        source: crate::identity::data::EntityId,
        content: &crate::content::RelationalContentAttachments,
        batches: Vec<WorkerIntentBatch>,
        mut roles: Vec<RequiredOutputRoleTarget>,
        mut naming: Option<crate::lineage::data::CommitNamingPlan>,
    ) -> Result<(), RelationalCoupledAssemblyFailure> {
        if self.next_authored_stage() != Some(source) {
            return Err(part::reject(Cause::UnadmittedAuthoredStage, source).into());
        }
        let start = super::succession::segment::SpanStart::of(&self.mutation.outcome.effect);
        let applied = self.apply_suffix(
            execution,
            part::SuffixWriter::Authored {
                stage: self.stages.len() + 1,
                source,
                roles: &mut roles,
            },
            content,
            batches,
            naming.as_mut(),
        )?;
        self.authored_writes.retain(
            execution,
            self.stages.len() + 1,
            applied.plan.plan(),
            &applied.records,
        )?;
        let output_ids = producer_posture::resolve_applied_roles(
            execution,
            &roles,
            &self.mutation.outcome.created_entities,
        )?;
        let span = start.end(&self.mutation.outcome.effect, applied.has_entity_deletions);
        let references = super::succession::guards::named_records(
            &applied.plan.plan().merged_intents,
            &roles,
            naming.as_ref(),
        );
        self.indexes.insert(
            super::succession::indexes::MemberId::Stage(self.stages.len()),
            &applied.records,
            references,
        );
        self.stages.push(CoupledAuthoredStagePart {
            span,
            content: content.clone(),
            roles,
            output_ids,
            source,
            input: applied.read,
            commands: applied.plan,
            records: applied.records,
            naming,
        });
        let latest = self.stages.last().expect("the actual stage just appended");
        self.advance_pin(
            execution,
            &applied.delta_state,
            &applied.content,
            &latest.records,
            &latest.input,
        )
    }
}
