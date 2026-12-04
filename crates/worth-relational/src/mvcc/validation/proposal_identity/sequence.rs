//! One canonical sequence reservation owner for ordinary and applied proposals.
use crate::history::data::CommitId;
use crate::identity::data::VersionId;
use crate::mvcc::RelationalTransactionValidationInput;
use crate::runtime::RelationalPreparationRuntime;
use crate::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use worth_relational_contracts::internal_port::transactions::data::outcomes::commit_preparation::CommitPreparationErrorOwnerPort as _;
use worth_relational_mutation::internal_port::mvcc::validation::proposal_identity::RelationalMutationProposalIdentityOwnerPort as _;
/// One preparation owns its commit coordinates across discarded cold drafts.
#[derive(Default)]
pub(in crate::mvcc) struct ReservedProposalCoordinates(Option<(VersionId, CommitId)>);

impl RelationalPreparationRuntime {
    pub(in crate::mvcc) fn reserve_proposal_sequence(
        &self,
        validation_input: &RelationalTransactionValidationInput,
        reserved: &mut ReservedProposalCoordinates,
    ) -> Result<(VersionId, u64, CommitId), TransactionCommitError> {
        if let Some(prior) = validation_input.coupled_proposal() {
            return Ok((
                prior.proposed_version_id(),
                prior.ordinal(),
                prior.commit_id(),
            ));
        }
        let proposed_version_id = match reserved.0 {
            Some((version, _)) => version,
            None => self.history.reserve_version_id().ok_or_else(|| {
                crate::transactions::data::outcomes::transaction_commit_error::TransactionCommitError::publication(
                    crate::publication::data::PublicationError::new(
                        crate::publication::bundle::publication_status::PublicationStage::BundleAssembly,
                        "canonical version sequence overflow",
                    ),
                )
            })?,
        };
        let ordinal = self.services.next_proposal_ordinal().ok_or_else(|| {
                crate::transactions::data::outcomes::transaction_commit_error::TransactionCommitError::preparation(
                    crate::transactions::data::outcomes::commit_preparation::CommitPreparationError::proposal_identity_exhausted(
                        validation_input.target_branch().clone(),
                        proposed_version_id,
                    ),
                )
            })?;
        let commit_id = match reserved.0 {
            Some((_, commit)) => commit,
            None => self.history.reserve_commit_id().ok_or_else(|| {
                crate::transactions::data::outcomes::transaction_commit_error::TransactionCommitError::publication(
                    crate::publication::data::PublicationError::new(
                        crate::publication::bundle::publication_status::PublicationStage::BundleAssembly,
                        "canonical commit identity capacity exhausted",
                    ),
                )
            })?,
        };
        reserved.0 = Some((proposed_version_id, commit_id));
        Ok((proposed_version_id, ordinal, commit_id))
    }
}
