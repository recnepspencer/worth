//! Describe a just-published successor from its live journal placement.
use super::export::export_retained_component;
use crate::runtime::state::subsystems::durability::checkpoint_selection::RelationalCheckpointManifestSelection;
use contracts::branch::recorded_basis::refusal::RelationalRecordedComponentRefusal as Refusal;
use contracts::branch::target::RelationalBranchRootDescriptor as Roots;
use worth_foundational::FoundationalBranchTarget;
use worth_relational_branch::internal_port::branch::basis::{
    AdmittedRelationalBranchBasis, AdmittedRelationalBranchBasisFieldsPort as _,
};
use worth_relational_branch::internal_port::branch::recorded_basis::RecordedRelationalComponentReferenceOwnerPort as _;
use worth_relational_branch::internal_port::branch::recorded_basis::{
    copying::CanonicalDescription, RecordedRelationalComponentReference,
};
use worth_relational_branch::internal_port::branch::root::commit_evidence::RelationalRootCommitEvidence;
use worth_relational_branch::internal_port::history::commit::envelope_residency::RelationalCommitEnvelopeResidency as Residency;
use worth_relational_branch::internal_port::history::commit::RelationalCommitIndexEntry;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::{
    CanonicalCommitEnvelope, CanonicalCommitEnvelopeBodyOwnerPort as _,
};
use worth_relational_branch::internal_port::runtime::state::subsystems::history::HistorySubsystem;
use worth_relational_contracts::internal_port as contracts;

/// The same description `export_retained_component` returns, without reading
/// the frame back, when `basis` pins the exact envelope allocation its live
/// journal entry authenticated. Any declined proof runs the full export, so
/// refusals, Memory and checkpoint subjects keep their original answers.
pub fn export_live_published_component(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    basis: &AdmittedRelationalBranchBasis,
    runtime_instance_id: u64,
    history: &HistorySubsystem,
    checkpoint_selection: &RelationalCheckpointManifestSelection,
    performed_envelope: impl Fn(
        contracts::history::data::coordinates::CommitId,
    ) -> Option<std::sync::Arc<Residency>>,
) -> Result<RecordedRelationalComponentReference, Refusal> {
    contracts::execution::request_custody::check_request(execution).map_err(Refusal::Request)?;
    worth_relational_branch::internal_port::branch::basis_identity_validation::require_local_retained_basis(
        runtime_instance_id,
        history,
        basis,
    )
    .map_err(Refusal::Basis)?;
    if let FoundationalBranchTarget::Basis(target) = basis.reference().target() {
        let commit_id =
            contracts::history::data::coordinates::CommitId(target.selected_commit_id());
        let root = &basis.owner_inner().root;
        let cell = history
            .commit_artifact(commit_id)
            .map(|artifact| artifact.envelope_residency())
            .or_else(|| performed_envelope(commit_id));
        let checkpoint = matches!(
            root.commit_evidence(),
            Some(RelationalRootCommitEvidence::Checkpoint(_))
        );
        if let (Some(cell), Some(envelope), false) = (cell, root.canonical_envelope(), checkpoint) {
            if let Some(entry) = cell.live_journal_index(envelope) {
                let described = live_description(
                    commit_id,
                    target.version_id(),
                    target.roots(),
                    root.descriptor(),
                    envelope,
                    &entry,
                );
                if let Some(description) = described {
                    contracts::execution::request_custody::check_request(execution)
                        .map_err(Refusal::Request)?;
                    return RecordedRelationalComponentReference::copy_original(
                        execution,
                        basis.descriptor(),
                        Some(description),
                    );
                }
            }
        }
    }
    export_retained_component(
        execution,
        basis,
        runtime_instance_id,
        history,
        checkpoint_selection,
        performed_envelope,
    )
}

/// The full export's agreement checks over the live entry: receipt, commit,
/// version, discovery, root and basis root. Its answer is the full export's
/// `(receipt, position, digest)`: the readback position equals the entry's,
/// and a journal-indexed export already takes the entry's digest.
pub fn live_description<'a>(
    commit_id: contracts::history::data::coordinates::CommitId,
    version: u64,
    roots: &'a Roots,
    basis_roots: Option<&Roots>,
    envelope: &'a CanonicalCommitEnvelope,
    entry: &RelationalCommitIndexEntry,
) -> Option<CanonicalDescription<'a>> {
    (entry.commit == envelope.commit
        && entry.commit.commit_id == commit_id
        && entry.commit.version_id.0 == version
        && entry.association_discovery == envelope.association_discovery()
        && &entry.root == roots
        && basis_roots == Some(roots))
    .then_some(CanonicalDescription {
        receipt: &envelope.commit,
        position: entry.position,
        artifact_digest: entry.payload_digest,
        roots,
    })
}
