//! Verified parents the assembly retains, and the identities by which routes
//! carry the parent outputs their derivations consumed.
use super::*;
impl<S: ApplicationSchema> CoupledApplicationAssembly<'_, '_, '_, S> {
    /// Return the committed publication held by the verified read.
    pub(in super::super) fn retained_parent_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        read: crate::domain_computation::primary_graph::provider::ParentRead,
    ) -> Result<
        Option<worth_relational::facade::mvcc::RelationalRequiredOutputPublication>,
        CoupledSourceReadStop,
    > {
        self.application
            .runtime
            .primary_provider
            .retained_parent_publication(execution, &self.root, read)
            .map_err(CoupledSourceReadStop::capture)
    }

    /// A fresh identity for an output this assembly retains or derives.
    pub fn next_read(&self) -> crate::domain_computation::primary_graph::provider::ParentRead {
        let read =
            crate::domain_computation::primary_graph::provider::ParentRead(self.parent_reads.get());
        self.parent_reads.set(read.0 + 1);
        read
    }
    /// The route prepared next consumes these parent outputs.
    pub fn consume(
        &self,
        reads: Vec<crate::domain_computation::primary_graph::provider::ParentRead>,
    ) {
        *self.consuming.borrow_mut() = reads;
    }
    pub fn consuming(&self) -> Vec<crate::domain_computation::primary_graph::provider::ParentRead> {
        self.consuming.borrow().clone()
    }
    pub fn retain_verified_parent(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        mut parent: super::super::producer::VerifiedAppliedParent,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<synchronous_outputs::AppliedOutputParent, CoupledSourceReadStop> {
        let read = self.next_read();
        parent.retained_as(read);
        self.register_retention(execution, &parent, read)?;
        let input = parent
            .publication()
            .map(|publication| candidate.current_output_input(execution, publication))
            .transpose()?;
        let applied = synchronous_outputs::AppliedOutputParent::new(
            parent.pin().clone(),
            parent.source(),
            input,
        )
        .identified(read);
        self.application
            .runtime
            .primary_provider
            .retain_candidate_read_support(
                execution,
                &self.root,
                parent.source(),
                self.applied_position(),
                None,
                crate::domain_computation::primary_graph::provider::CandidateReadSupport::Parent(
                    Box::new(parent),
                ),
            )
            .map_err(execution::denial::candidate_support_denied)?;
        Ok(applied)
    }
}
