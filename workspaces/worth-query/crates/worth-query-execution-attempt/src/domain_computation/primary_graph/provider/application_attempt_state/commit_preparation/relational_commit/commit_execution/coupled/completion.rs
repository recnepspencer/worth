//! Post-World coupled member origin matching and session handoff.
use super::*;

pub(in super::super::super) fn finish_group_origins_into(
    members: &mut [CoupledApplicationMember],
    prepared: Option<worth_relational::facade::mvcc::RelationalPreparedOutputPublications>,
    committed: &worth_relational::facade::transactions::CommitResult,
) {
    let Some(prepared) = prepared else {
        return;
    };
    for publication in prepared
        .finish(committed)
        .expect("group custody finishes only its performed Native envelope")
        .into_publications()
    {
        if let Some(member) = members.iter_mut().find(|member| {
            member.producer_route().is_some_and(|(producer, meaning)| {
                producer == publication.producer() && meaning == publication.meaning()
            })
        }) {
            let slot = &mut member
                .owned
                .as_mut()
                .expect("actual extracted writer")
                .commit
                .as_mut()
                .expect("prepared writer")
                .publication;
            assert!(
                slot.replace(publication).is_none(),
                "one performed origin for each admitted writer"
            );
        }
    }
    assert!(
        members.iter().all(|member| {
            let prepared = member
                .owned
                .as_ref()
                .expect("actual participant")
                .commit
                .as_ref()
                .expect("prepared participant");
            prepared.publication.is_some() == prepared.publication_required
        }),
        "Native finishes exactly the owned participants; ordinary writers have no origin"
    );
}

pub(in super::super::super) fn build_member_session(
    member: &mut CoupledApplicationMember,
    before: &SnapshotHandle,
    next_basis: &worth_relational::facade::branch::AdmittedRelationalBranchBasis,
    committed: &std::sync::Arc<worth_relational::facade::transactions::CommitResult>,
    product_publication: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationReceipt,
    coupled_deletions: &super::super::super::evidence_seal::postcommit_currentness::coupled_deletions::CoupledCommitDeletions,
) -> WorthQueryCommittedApplicationSession {
    let owned = member
        .owned
        .take()
        .expect("one transfer from extracted writer to performed evidence");
    let prepared = owned.commit.expect("pre-effect writer preparation");
    WorthQueryCommittedApplicationSession {
        attempt: owned.attempt,
        work: owned.work,
        members: Vec::new(),
        prepared_group_publications: None,
        group_evidence: None,
        group_emissions: None,
        own_publication: prepared.publication,
        own_records: Some(prepared.records),
        predicate: None,
        index_maintenance_work: Default::default(),
        retained_preimage: prepared.retained_preimage,
        preimage_retention_work: prepared.preimage_work,
        before: before.clone(),
        next_basis: next_basis.clone(),
        committed: std::sync::Arc::clone(committed),
        published_snapshot_custody: PublishedSnapshotCustody::SettledReleased,
        prepared_touched_records: prepared.touched,
        product_publication: product_publication.clone(),
        managed_views: None,
        source_fact_rebase: prepared.rebase,
        required_prerequisites: prepared.required,
        prepared_lineage_slot: prepared.slot,
        prepared_output_witness: prepared.witness,
        coupled_deletions: coupled_deletions.clone(),
    }
}

impl WorthQueryCommittedApplicationSession {
    pub(in super::super) fn finish_group_origins(&mut self) {
        finish_group_origins_into(
            &mut self.members,
            self.prepared_group_publications.take(),
            &self.committed,
        );
    }

    pub(in super::super) fn take_member_session(
        &self,
        member: &mut CoupledApplicationMember,
    ) -> WorthQueryCommittedApplicationSession {
        build_member_session(
            member,
            &self.before,
            &self.next_basis,
            &self.committed,
            &self.product_publication,
            &self.coupled_deletions,
        )
    }
}
