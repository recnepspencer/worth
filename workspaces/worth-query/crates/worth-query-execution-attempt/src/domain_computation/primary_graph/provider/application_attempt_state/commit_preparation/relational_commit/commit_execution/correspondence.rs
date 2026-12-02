//! Canonical output correspondence is admitted before Native's World effect.
use super::*;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;

#[derive(Debug)]
pub(in super::super) enum OutputCorrespondencePreparationDenial {
    Native(worth_relational::facade::mvcc::TransactionCommitError),
    Mismatch {
        cause:
            crate::domain_computation::primary_graph::WorthQueryApplicationOutputProjectionDenial,
        role: String,
    },
}

pub(in super::super) fn admit_members(
    members: &mut [crate::domain_computation::primary_graph::provider::CoupledApplicationMember],
    prepared: &worth_relational::facade::mvcc::RelationalPreparedOutputPublications,
) -> Result<(), OutputCorrespondencePreparationDenial> {
    let correspondence_denial =
        |(cause, role)| OutputCorrespondencePreparationDenial::Mismatch { cause, role };
    for member in members {
        if !member
            .owned
            .as_ref()
            .expect("actual participant")
            .commit
            .as_ref()
            .expect("prepared participant")
            .publication_required
        {
            // Native allocation correspondence was admitted from the real
            // ordinary part before candidate preparation, with no origin.
            continue;
        }
        let crate::domain_computation::primary_graph::provider::CoupledApplicationMemberKind::Producer { producer, meaning } = &member.kind else { continue };
        member
            .owned
            .as_mut()
            .expect("actual prepared coupled writer")
            .attempt
            .admit_owned_output_correspondence(prepared, producer, meaning)
            .map_err(correspondence_denial)?;
    }
    Ok(())
}

pub(super) fn admit(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    provider: &WorthQueryPrimaryGraphProvider,
    attempt: &mut WorthQueryPrimaryGraphApplicationAttempt,
    members: &mut [crate::domain_computation::primary_graph::provider::CoupledApplicationMember],
    candidate: &worth_relational::facade::mvcc::PreparedRelationalCommitCandidate,
    prepared_group_publications: Option<
        &worth_relational::facade::mvcc::RelationalPreparedOutputPublications,
    >,
) -> Result<(), OutputCorrespondencePreparationDenial> {
    let correspondence_denial =
        |(cause, role)| OutputCorrespondencePreparationDenial::Mismatch { cause, role };
    if let Some(prepared) = prepared_group_publications {
        admit_members(members, prepared)?;
    } else if let Some(publisher) = &provider.graph.application_publication_ref() {
        let publications = candidate
            .prepare_required_output_publications(execution, &publisher.native)
            .map_err(OutputCorrespondencePreparationDenial::Native)?;
        attempt
            .admit_output_correspondence(&publications)
            .map_err(correspondence_denial)?;
    }
    Ok(())
}

impl OutputCorrespondencePreparationDenial {
    pub(super) fn into_memory_stop(
        self,
    ) -> crate::domain_computation::WorthQueryProviderSessionCommitStop {
        match self {
            Self::Native(cause) => transaction_commit_stop(cause),
            Self::Mismatch { cause, role } => crate::domain_computation::WorthQueryProviderSessionCommitStop::PreEffectDenied(
                WorthQueryProviderSessionFailure::new(
                    crate::domain_computation::WorthQueryProviderSessionDenialKind::OutputCorrespondenceMismatch { cause },
                    WorthQueryProviderSessionProtocolStage::Commit,
                    format!("canonical output correspondence differs at role {role}"),
                    Default::default(),
                ),
            ),
        }
    }
}
