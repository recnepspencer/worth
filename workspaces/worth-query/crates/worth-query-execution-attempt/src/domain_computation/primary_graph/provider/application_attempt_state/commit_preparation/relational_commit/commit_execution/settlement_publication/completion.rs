//! Matching World delivery transfers the reserved writers into pending cutover.
use super::super::super::evidence_seal;
use super::super::publication;
use super::*;
use crate::domain_computation::primary_graph::application_query::derived_view::PredicatePreparationRetirement;
use crate::domain_computation::primary_graph::provider::pending_application_publication::WorthQueryPendingApplicationPublication;
use worth_query_execution_runtime::facade::ports::ProductPublicationReceiptInternalPort as _;

impl WorthQueryReservedSettlementCommit {
    /// Settle every coupled producer member and the settlement root atomically
    /// through pending publication custody after World performed the merge.
    pub fn finish_performed(
        self,
        execution: &ExecutionRequest<'_, '_>,
        provider: &WorthQueryPrimaryGraphProvider,
        performed: PerformedCompositePublication,
        retired: &mut PredicatePreparationRetirement,
    ) -> Result<WorthQueryPublishedSettlement, WorthQuerySettlementPublicationDenial> {
        let Some(committed) = performed
            .component_results()
            .retain_relational_commit_result()
            .filter(|commit| commit.envelope().commit.commit_id == self.qualified.commit)
            .filter(|_| performed.attempt_identity() == self.planned.attempt_identity())
            .filter(|_| {
                self.qualified
                    .prepared
                    .movement
                    .matches_performed(&performed)
            })
        else {
            return Err(WorthQuerySettlementPublicationDenial::ForeignPerformed(
                Box::new((self, performed)),
            ));
        };
        let receipt = self.receipt.fill(performed.consume(), None);
        let completion = self.completion;
        let next_basis = receipt
            .publication()
            .commit()
            .basis()
            .relational_basis()
            .clone();
        let mut prepared = self.qualified.prepared;
        if let Some(managed_views) = prepared.managed_views.take() {
            managed_views.apply(Some(&committed), &next_basis, &receipt);
        }
        coupled::finish_group_origins_into(
            &mut prepared.members,
            prepared.prepared_group_publications.take(),
            &committed,
        );
        let coupled_deletions = evidence_seal::postcommit_currentness::coupled_deletions::CoupledCommitDeletions::default();
        let publication_result = provider.graph.with_runtime(execution, |runtime| {
            for member in &mut prepared.members {
                let mut session = coupled::build_member_session(
                    member,
                    prepared.before.as_snapshot(),
                    &next_basis,
                    &committed,
                    &receipt,
                    &coupled_deletions,
                );
                let evidence = evidence_seal::seal_on_runtime(execution, runtime, &mut session);
                let mut pending =
                    publication::prepare_pending(provider, runtime, session, evidence);
                pending.omit_shared_before_lease();
                member.pending = Some(pending);
            }
            let mut pending = WorthQueryPendingApplicationPublication::new_settlement(
                prepared.before.into_publication(),
                next_basis,
                Arc::clone(&committed),
                receipt.clone(),
                prepared.before_observation,
                prepared.delivery,
                completion.clone(),
            );
            pending.retain_members(prepared.members, prepared.group_emissions);
            let result = provider.install_and_publish_application(
                execution,
                runtime,
                prepared.recovery,
                pending,
                &mut prepared.predicate,
                retired,
            );
            crate::relational_snapshot_release::release_query_snapshot(
                runtime,
                &committed.snapshot,
            );
            result
        });
        publication_result.map_err(|cause| {
            WorthQuerySettlementPublicationDenial::PendingRecovery {
                cause,
                completion: completion.clone(),
            }
        })?;
        Ok(completion
            .take()
            .expect("successful cutover completes the settlement receipt"))
    }
}
