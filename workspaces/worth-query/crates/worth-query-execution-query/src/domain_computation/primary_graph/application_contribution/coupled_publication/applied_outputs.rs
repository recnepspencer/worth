//! Prerequisite lookup borrows only writers appended by this actual assembly.
use super::*;
use crate::domain_computation::primary_graph::{
    invariant_projection::{
        WorthQueryCurrentOutputDenial, WorthQueryCurrentOutputDenialKind as Kind,
    },
    provider::AppliedOutputParticipants,
};
impl<S: ApplicationSchema> AppliedOutputParticipants for CoupledApplicationAssembly<'_, '_, '_, S> {
    fn has_settled_parent_basis(&self) -> bool {
        self.causal_merge
    }

    fn verified_upstream(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        family: &str,
        source: worth_relational::facade::identity::EntityId,
        pin: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
    ) -> Result<
        Option<worth_relational::facade::mvcc::RelationalRequiredOutputPublication>,
        WorthQueryCurrentOutputDenial,
    > {
        if self.root.settlement_root().is_none() {
            return Ok(None);
        }
        self.application
            .primary_provider
            .verified_upstream_publication(
                execution,
                &self.root,
                self.before,
                &self.consuming.borrow(),
                family,
                source,
                pin,
            )
            .map_err(|_| WorthQueryCurrentOutputDenial::new(Kind::OutputUnavailable, family))
    }

    fn visit(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        family: &str,
        source: worth_relational::facade::identity::EntityId,
        settled_only: bool,
        consume: &mut dyn FnMut(
            crate::domain_computation::WorthQueryProviderSessionView<'_>,
        ) -> Result<(), WorthQueryCurrentOutputDenial>,
    ) -> Result<(), WorthQueryCurrentOutputDenial> {
        for writer in self.writers.borrow().iter() {
            // This is the actual candidate roster, never the provider's live population.
            // Charge narrowing itself; no hidden provider-wide prefilter or second index.
            execution
                .run_native_with_checkpoint(|context| {
                    crate::domain_computation::primary_graph::admitted_capture::checkpoint(
                        context,
                        (family.len() + writer.meaning.family.len() + 1) as u64,
                    )
                })
                .map_err(|cause| {
                    WorthQueryCurrentOutputDenial::new(Kind::ExecutionRequest(cause.into()), family)
                })?
                .0
                .map_err(|cause| {
                    WorthQueryCurrentOutputDenial::new(Kind::ExecutionRequest(cause.into()), family)
                })?;
            if writer.meaning.source_scope != source || writer.meaning.family != family {
                continue;
            }
            if settled_only
                && (self.root.settlement_root().is_none()
                    || !writer.producer.declaration.supplies_settled_upstream()
                    || !self.consuming.borrow().contains(&writer.produces))
            {
                continue;
            }
            let Some(CoupledWriterStage::Inspected(writer)) = writer.stage.as_ref() else {
                return Err(WorthQueryCurrentOutputDenial::new(
                    Kind::OutputUnavailable,
                    family,
                ));
            };
            consume(writer.session())?;
        }
        Ok(())
    }
    fn retain_source_alignment(
        &self,
        alignment: std::sync::Arc<
            crate::domain_computation::primary_graph::application_attempt::AppliedSourceAlignment,
        >,
        observed: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
    ) {
        self.alignments.borrow_mut().retain(alignment, observed);
    }
    fn retain_group_read(&self, scheme: &str) {
        self.candidate_reads.borrow_mut().groups.retain(scheme);
    }
    fn retain_pending_name_read(
        &self,
        read: worth_query_execution_contracts::facade::PendingNameRead,
    ) {
        self.candidate_reads.borrow_mut().pending.retain(read);
    }
}
