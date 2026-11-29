use worth_relational_contracts::internal_port::history::data::coordinates::CommitId;
use worth_relational_contracts::internal_port::history::data::commit_receipt::RelationalCommitReceipt;
use worth_relational_branch::internal_port::publication::data::publication_settlement_repair_error::PublicationSettlementRepairError;
use worth_relational_durability::internal_port::runtime::state::subsystems::durability::checkpoint_selection::RelationalCheckpointManifestSelection;
use crate::runtime::state::subsystems::history::history_canonical_routes::{
    publication_requires_settlement, settled_performed_commit_receipt, RelationalPublicationHistory,
};

/// Resolve a settled commit identity that no longer has a pending record.
///
/// Return the original receipt from settled performed custody or the actual
/// recovery-admitted checkpoint catalog. This does not promote recovered
/// meaning to a live performed effect or execute derived work again.
pub(crate) fn settled_receipt_without_record(
    history: &RelationalPublicationHistory,
    checkpoint: &RelationalCheckpointManifestSelection,
    commit_id: CommitId,
) -> Result<RelationalCommitReceipt, PublicationSettlementRepairError> {
    if publication_requires_settlement(history, commit_id) {
        return Err(PublicationSettlementRepairError::RecoveryUnavailable { commit_id });
    }
    if let Some(artifact) = history.commit_artifact(commit_id) {
        let cell = artifact.envelope_residency();
        if let Some((entry, source)) = cell.source_placement()
            && let Some(admitted) = checkpoint
                .admitted_commit(&entry)
                .map_err(|_| PublicationSettlementRepairError::RecoveryUnavailable { commit_id })?
        {
            if !checkpoint
                .matches_admitted_source(&admitted, &source)
                || !matches!(
                    history.associated_effect_settlement(&entry, &cell),
                    Some(worth_relational_durability::internal_port::durability::authority::associated_effects::RelationalAssociatedEffectSettlement::CheckpointReadmitted)
                )
            {
                return Err(PublicationSettlementRepairError::RecoveryUnavailable {
                    commit_id,
                });
            }
            return Ok(admitted.index().commit.clone());
        }
    }
    // The receipt is an immutable indexed fact on `by_commit`: a settled
    // performed commit whose envelope body went cold keeps it, while cold
    // checkpoint entries stay gated by the admission check above.
    settled_performed_commit_receipt(history, commit_id)
        .ok_or(PublicationSettlementRepairError::RecoveryUnavailable { commit_id })
}
