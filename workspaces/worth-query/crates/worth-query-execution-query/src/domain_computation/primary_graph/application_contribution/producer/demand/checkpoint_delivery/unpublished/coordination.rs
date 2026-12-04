use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;

impl<S: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<S> {
    pub fn close_unpublished_checkpoint(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        interest: &WorthQueryOutputDemandInterest,
        returned: &mut Option<Checkpoint>,
    ) -> Result<(), crate::domain_computation::primary_graph::WorthQueryOutputReadCloseDenial> {
        use crate::domain_computation::primary_graph::WorthQueryOutputReadCloseDenial as Denial;
        let Some((claim, checkpoint)) = self
            .outputs
            .output_demands
            .begin_unpublished_close(interest)?
        else {
            return Ok(());
        };
        let mut loan = PublicationLoan::new(checkpoint, |checkpoint| {
            use crate::domain_computation::primary_graph::application_output_demand::CheckpointFinishStop;
            match self
                .outputs
                .output_demands
                .finish_checkpoint_owned(interest, claim, checkpoint, None)
            {
                Ok(()) | Err(CheckpointFinishStop::Restored(_)) => Ok(()),
                Err(CheckpointFinishStop::Returned(stop, checkpoint)) => {
                    assert!(returned.is_none(), "one original checkpoint cleanup owner");
                    *returned = Some(checkpoint);
                    Err(stop)
                }
            }
        });
        let result = loan
            .owner()
            .ok_or(Denial::NativePublicationRetained)
            .and_then(|owner| owner.close(phase, self));
        loan.finish().map_err(Denial::Cleanup)?;
        result
    }

    pub fn advance_unpublished_checkpoint(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        producer: &str,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        request: &WorthQueryRequestScope,
        invocation: &worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,
        owner: Box<
            dyn worth_query_execution_lineage::facade::ports::PendingProducerPublicationPort,
        >,
        ready_backing: crate::domain_computation::primary_graph::application_output_demand::PreparedReadyBacking,
        finish: impl FnOnce(Checkpoint) -> Result<(), WorthQueryOutputDemandDenial>,
    ) -> Result<bool, WorthQueryOutputDemandDenial> {
        let mut loan = PublicationLoan::new(
            Checkpoint::PublicationPending {
                owner,
                ready_backing,
            },
            finish,
        );
        let entry = self
            .installed_producers
            .entries
            .get(producer)
            .expect("a claimed checkpoint retains its original installed producer");
        let owner = loan.owner().ok_or_else(|| {
            WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignSettlement,
                "pending producer publication owner",
            )
        })?;
        match entry.executor.recover_publication(
            phase,
            self,
            principal,
            request,
            invocation,
            entry.edition,
            owner,
        ) {
            Ok(Some(performed)) => {
                loan.performed(performed);
                loan.finish().map(|()| true)
            }
            Ok(None) => {
                loan.finish()?;
                Ok(false)
            }
            Err(stop) => {
                // Keep the row idle with its actual pending owner. The refusal
                // belongs to this invocation and cannot reschedule its producer.
                loan.finish()?;
                Err(stop)
            }
        }
    }
}
