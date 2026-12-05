use worth_relational_contracts::internal_port::branch::identity::{
    RelationalBranchIdentity, RelationalBranchIdentityOwnerPort as _,
};
use worth_relational_durability::internal_port::durability::authority::recorded_component_readmission::RefusedRelationalRecordedComponentOwnerPort as _;
use worth_relational_durability::internal_port::durability::authority::RecoveredRelationalBranchBasisOwnerPort as _;
use super::{RefusedRelationalRecordedComponent, RelationalRecordedComponentAdmissionCause};
use crate::branch::recorded_basis::{
    RecordedRelationalComponentReference as Recorded, RecordedRelationalComponentTarget as Target,
};
use crate::branch::{basis::RelationalBranchBasisDescriptor, root::RelationalBranchRoot};
use crate::durability::authority::recovered_runtime::RecoveredRelationalRuntimeAuthority;
use crate::durability::authority::RecoveredRelationalBranchBasis;
use crate::runtime::RelationalRuntime;
use std::sync::Arc;

impl RecoveredRelationalRuntimeAuthority {
    /// Admit a recorded Empty or Canonical component from this recovery's
    /// actual image. Caller data cannot choose a later root or live identity.
    pub fn admit_recorded_component(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        recorded: &Recorded,
    ) -> Result<RecoveredRelationalBranchBasis, RefusedRelationalRecordedComponent> {
        use RelationalRecordedComponentAdmissionCause as Cause;
        let refused = |cause| RefusedRelationalRecordedComponent::from_refusal(cause, None);
        crate::execution::check_request(execution)
            .map_err(|cause| refused(Cause::Request(cause)))?;
        if self.runtime_instance_id != runtime.runtime_instance_id() {
            return Err(refused(Cause::ForeignRecoveryRuntime));
        }
        let _operation = runtime
            .owner_binding()
            .admit()
            .ok_or_else(|| refused(Cause::OwnerUnavailable))?;
        let (root, descriptor) = self
            .recovered_roots
            .exact_image(
                execution,
                &runtime.history,
                &runtime.config.schema.registry,
                &runtime.services.symbols,
                recorded,
            )
            .map_err(|cause| refused(Cause::Source(cause)))?
            .ok_or_else(|| refused(Cause::MissingRecoveredImage))?;
        match recorded.target() {
            Target::Empty
                if matches!(
                    descriptor.reference().target(),
                    worth_foundational::FoundationalBranchTarget::Empty
                ) && root.id() == 0
                    && root.descriptor().is_none() => {}
            Target::Canonical(target) => {
                let evidence = root
                    .commit_evidence()
                    .ok_or_else(|| refused(Cause::RecordedTargetMismatch))?;
                if evidence.receipt() != target.receipt()
                    || root.descriptor() != Some(target.roots())
                {
                    return Err(refused(Cause::RecordedTargetMismatch));
                }
                let artifact = runtime
                    .history
                    .commit_artifact(target.receipt().commit_id)
                    .ok_or_else(|| refused(Cause::MissingRecoveredImage))?;
                let (entry, source) = artifact
                    .envelope_residency()
                    .source_placement()
                    .ok_or_else(|| refused(Cause::MemoryOnly))?;
                if entry.commit != *target.receipt()
                    || entry.position != target.position()
                    || &entry.payload_digest != target.artifact_digest()
                    || &entry.root != target.roots()
                {
                    return Err(refused(Cause::RecordedTargetMismatch));
                }
                match evidence {
                    crate::branch::RelationalRootCommitEvidence::Original(original) => {
                        let admitted = crate::durability::history_source_readmission::readmit_original_positioned(
                            &artifact.envelope_residency(),
                            execution,
                        )
                            .map_err(|cause| refused(Cause::Source(cause)))?;
                        if !crate::durability::canonical_commit_artifact::RelationalCanonicalCommitArtifact::matches_positioned_payload_for_request(
                            &admitted, original.envelope(), execution,
                        ).map_err(|cause| refused(Cause::Source(cause)))? {
                            return Err(refused(Cause::RecordedTargetMismatch));
                        }
                    }
                    crate::branch::RelationalRootCommitEvidence::Checkpoint(commit) => {
                        if !runtime
                            .durability
                            .checkpoint_selection()
                            .matches_admitted_source(commit, &source)
                            || commit.index() != entry.as_ref()
                        {
                            return Err(refused(Cause::RecordedTargetMismatch));
                        }
                    }
                }
            }
            _ => return Err(refused(Cause::RecordedTargetMismatch)),
        }
        crate::execution::check_request(execution)
            .map_err(|cause| refused(Cause::Request(cause)))?;
        self.bind_recovered_root(runtime, descriptor, root)
    }

    fn bind_recovered_root(
        &self,
        runtime: &RelationalRuntime,
        descriptor: RelationalBranchBasisDescriptor,
        root: Arc<RelationalBranchRoot>,
    ) -> Result<RecoveredRelationalBranchBasis, RefusedRelationalRecordedComponent> {
        use RelationalRecordedComponentAdmissionCause as Cause;
        let refused = |cause| RefusedRelationalRecordedComponent::from_refusal(cause, None);
        let branch = descriptor.branch_id();
        let Some(cell) = runtime.history.branch_cell(branch) else {
            // The exact recovered image can outlive the branch's publication cell.
            if !runtime.history.branch_cells.is_name_retired(branch) {
                return Err(refused(Cause::MissingRecoveredImage));
            }
            let identity = RelationalBranchIdentity::new(self.runtime_instance_id, branch.clone());
            return runtime
                .history
                .retention_owner
                .admit_recovered_retired_basis(descriptor, identity, root)
                .map(RecoveredRelationalBranchBasis::from_readmission)
                .map_err(|cause| refused(Cause::Basis(cause)));
        };
        let binding = cell
            .head_retention()
            .binding()
            .map_err(|_| refused(Cause::MissingRecoveredImage))?;
        let historical_root = root.commit_receipt().is_some()
            && !cell.root().is_some_and(|head| Arc::ptr_eq(&head, &root));
        let basis = crate::branch::issue_admitted_relational_branch_basis_with_retention(
            descriptor,
            cell.identity().clone(),
            root,
            Some(cell.publication_cell()),
            &binding,
        )
        .map_err(|cause| refused(Cause::Basis(cause)))?;
        if historical_root {
            // This allocation never went through head retirement in this runtime.
            runtime
                .history
                .retention_owner
                .track_recovered_historical_basis(&basis)
                .map_err(|cause| {
                    RefusedRelationalRecordedComponent::from_refusal(
                        Cause::Basis(cause),
                        Some(basis.clone()),
                    )
                })?;
        }
        match cell.register_basis(basis.clone()) {
            Ok(basis) => Ok(RecoveredRelationalBranchBasis::from_readmission(basis)),
            Err(cause) => Err(RefusedRelationalRecordedComponent::from_refusal(
                Cause::Basis(cause),
                Some(basis),
            )),
        }
    }
}
