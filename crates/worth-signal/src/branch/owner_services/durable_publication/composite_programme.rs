//! Prepare a cold successor and deliver it through the ordinary composite task.
use super::composite::CompositePublicationAuthorization;
use super::{
    SignalDurableAdvanceDenial as Denial, SignalDurableAdvanceTask, SignalDurableBranchMutationPort,
};
use crate::branch::owner_services::{SignalDurableBranchSourcePort, SignalDurableSourceDenial};
use crate::durability::{
    SignalAuthoredImage, SignalCompositeAdvanceBinding, SignalDurableAuthoredChange,
    SignalPreparedProgrammeTopology, SignalProgrammeInstallation, SignalRuntimeAuthoredImage,
};
use std::sync::Arc;
use worth_execution::ExecutionRequest;

impl<D, I, E, Ctx, T> SignalDurableBranchMutationPort<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Admit descriptive images against the actual branch before requesting
    /// any publication reservation. The retained candidate stays cold.
    pub fn prepare_programme_topology(
        &self,
        expected: &crate::branch::AdmittedSignalBranchBasis,
        image: &SignalAuthoredImage,
        runtime: &SignalRuntimeAuthoredImage,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<SignalPreparedProgrammeTopology, Denial> {
        let state = self.state.upgrade().ok_or(Denial::OwnerUnavailable)?;
        let owner = state.owner()?;
        if !owner.basis_has_owner_affinity(expected) {
            return Err(Denial::Source(SignalDurableSourceDenial::ForeignBasis));
        }
        let port = SignalDurableBranchSourcePort::new(
            state.owner.clone(),
            Arc::downgrade(&state),
            state.binding(),
            Arc::clone(&state.vocabulary),
        );
        let branch = image.branch();
        let descriptor = port.observe(branch).map_err(Denial::Source)?;
        let actual = port
            .readmit_descriptor(&descriptor)
            .map_err(Denial::Source)?;
        if actual.basis().admission_identity() != expected.admission_identity()
            || runtime.branch() != branch
        {
            return Err(Denial::Source(
                SignalDurableSourceDenial::DescriptorMismatch,
            ));
        }
        let issuance = state
            .source
            .lock()
            .map_err(|_| Denial::PublicationStatePoisoned)?
            .frontiers
            .node_issuance_root(branch);
        let admission = owner
            .admit()
            .map_err(super::super::mutation_port::map_advance_admission_denial)
            .map_err(Denial::Mutation)?;
        let id = expected.owner_branch_id();
        let cell = owner
            .lookup_cell(&admission, id)
            .map_err(|cause| super::super::mutation_port::map_advance_registry_denial(cause, id))
            .map_err(Denial::Mutation)?;
        cell.inspect_durable_source(&admission, |live| {
            let selected = live
                .durable_descriptor()
                .map_err(SignalDurableSourceDenial::Frame)?;
            if selected.as_ref() != Some(&descriptor) {
                return Ok(Err(Denial::Source(
                    SignalDurableSourceDenial::DescriptorMismatch,
                )));
            }
            Ok((|| {
                let graph = live
                    .state()
                    .graph()
                    .prepare_programme_successor(request, image, issuance)
                    .map_err(Denial::Image)?;
                crate::logic::transaction::SignalRuntimeConfig::readmit_authored_image(
                    request,
                    runtime,
                    &graph,
                    &state.vocabulary,
                )
                .map_err(Denial::Image)?;
                Ok(SignalPreparedProgrammeTopology {
                    expected: actual,
                    graph,
                    runtime: runtime.clone(),
                })
            })())
        })
        .map_err(Denial::Source)?
    }

    pub fn begin_composite_programme_publication(
        &self,
        execution: ExecutionRequest<'_, '_>,
        binding: SignalCompositeAdvanceBinding,
        grant: worth_proof::AdmittedCompositeSignalPublication,
        runtime_ctx: &mut Ctx,
        cancellation: &super::super::SignalOwnerCancellationToken,
        successor: SignalPreparedProgrammeTopology,
    ) -> Result<SignalDurableAdvanceTask, Denial> {
        let (expected, association, commitment) = binding.into_parts();
        let SignalPreparedProgrammeTopology {
            expected: staged,
            graph,
            runtime,
        } = successor;
        if staged.descriptor() != expected.descriptor()
            || staged.basis().admission_identity() != expected.basis().admission_identity()
            || staged.fence() != expected.fence()
        {
            return Err(Denial::Source(
                SignalDurableSourceDenial::DescriptorMismatch,
            ));
        }
        let state = self.state.upgrade().ok_or(Denial::OwnerUnavailable)?;
        let config = crate::logic::transaction::SignalRuntimeConfig::readmit_authored_image(
            &execution,
            &runtime,
            &graph,
            &state.vocabulary,
        )
        .map_err(Denial::Image)?;
        self.begin_prepared(
            execution,
            &expected,
            runtime_ctx,
            cancellation,
            |_| Ok(()),
            Some(SignalDurableAuthoredChange::Programme(Box::new(
                SignalProgrammeInstallation {
                    source: staged.descriptor().clone(),
                    graph,
                    config,
                },
            ))),
            Some(CompositePublicationAuthorization {
                grant,
                association,
                commitment,
            }),
        )
    }
}
