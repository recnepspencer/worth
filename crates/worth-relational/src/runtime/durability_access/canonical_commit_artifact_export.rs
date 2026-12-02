use worth_relational_durability::internal_port::durability::canonical_commit_artifact::retained_export::RelationalCanonicalCommitArtifactsOwnerPort as _;
use super::DurabilityAccess;
use worth_relational_branch::internal_port::history::commit::identity::RelationalCommitIdentityOwnerPort as _;
use crate::durability::canonical_commit_artifact::RelationalCanonicalCommitArtifacts;
use crate::facade::durability::{
    RelationalCanonicalCommitArtifact, RelationalCanonicalCommitArtifactEncodeDenial,
};
use crate::facade::history::RelationalCommitIdentity;
use worth_execution::ExecutionRequest;

impl DurabilityAccess<'_> {
    /// Export one original performed commit selected by a retained owner.
    /// Unrelated commits are never enumerated or faulted in.
    pub fn canonical_commit_artifact(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        commit: &RelationalCommitIdentity,
    ) -> Option<
        Result<RelationalCanonicalCommitArtifact, RelationalCanonicalCommitArtifactEncodeDenial>,
    > {
        let receipt = self
            .runtime
            .history()
            .immutable_commit_receipt(commit.commit_id())?;
        if receipt.version_id != commit.version_id()
            || &receipt.branch_id != commit.authoring_branch()
        {
            return None;
        }
        let cell = self
            .runtime
            .history
            .commit_artifact(commit.commit_id())
            .map(|artifact| artifact.envelope_residency())
            .or_else(|| {
                self.runtime
                    .history
                    .performed_envelope_residency(commit.commit_id())
            })?;
        let position = cell
            .journal_index()
            .map(|entry| entry.position)
            .or_else(|| {
                cell.positioned_if_resident()
                    .map(|commit| commit.position())
            })?;
        RelationalCanonicalCommitArtifacts::new(
            std::collections::BTreeMap::from([(position, cell)]),
            *execution,
        )
        .next()
    }

    /// Export the performed commit `commit_id` of this runtime, wherever its
    /// branch's World history spliced it out.
    pub fn canonical_commit_artifact_of(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        commit_id: crate::history::data::CommitId,
    ) -> Option<
        Result<RelationalCanonicalCommitArtifact, RelationalCanonicalCommitArtifactEncodeDenial>,
    > {
        let receipt = self.runtime.history().immutable_commit_receipt(commit_id)?;
        let identity = RelationalCommitIdentity::new(
            receipt.commit_id,
            receipt.version_id,
            receipt.branch_id.clone(),
        );
        self.canonical_commit_artifact(execution, &identity)
    }

    /// The runtime's retained performed canonical commits, in strictly
    /// increasing stream position, as artifacts. This reads the same
    /// performed publication stream checkpoints select from; it is not a
    /// second history store.
    ///
    /// The selection is fixed when called. New Memory publications verify and
    /// share their retained original frame when pulled, without encoding or a
    /// replacement byte allocation. Legacy and Journal paths keep their ordinary
    /// export behavior. Selection costs O(retained commits) shared metadata;
    /// verifying an original costs O(artifact bytes), with no new payload copy.
    pub fn canonical_commit_artifacts<'scope, 'authority>(
        &self,
        execution: &ExecutionRequest<'scope, 'authority>,
    ) -> RelationalCanonicalCommitArtifacts<'scope, 'authority> {
        let mut selected = std::collections::BTreeMap::new();
        for artifact in self.runtime.history.commit_artifacts() {
            let cell = artifact.envelope_residency();
            let position = cell
                .journal_index()
                .map(|entry| entry.position)
                .or_else(|| {
                    cell.positioned_if_resident()
                        .map(|commit| commit.position())
                });
            if let Some(position) = position {
                selected.insert(position, cell);
            }
        }
        for commit in self.runtime.history.positioned_canonical_commits_snapshot() {
            if let Some(cell) = self
                .runtime
                .history
                .performed_envelope_residency(commit.commit.commit_id)
            {
                selected.entry(commit.position()).or_insert(cell);
            }
        }
        RelationalCanonicalCommitArtifacts::new(selected, *execution)
    }
}
