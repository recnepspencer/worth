//! Original source coordinates resolve only already-folded exact observations.
use super::*;
use worth_relational_branch::internal_port::branch::basis_descriptor::RelationalBranchBasisPosture;
use worth_relational_branch::internal_port::branch::recorded_basis::RecordedRelationalComponentTarget as Target;
impl WorldSources<'_> {
    pub(super) fn source(&self, fold: &Fold, source: &Source) -> Result<(BranchId, Axes), Refusal> {
        match source {
            Source::Recorded(recorded) => {
                let descriptor = recorded.descriptor();
                let state = fold
                    .observations
                    .get(&ObservationKey::of_descriptor(descriptor))
                    .ok_or_else(|| {
                        malformed("World source has no exact folded Native observation")
                    })?;
                if state.removed
                    || descriptor.posture() != RelationalBranchBasisPosture::Live
                    || !state.matches_target(descriptor.reference().target())
                    || self.schemas.get(&state.schema) != Some(&descriptor.schema_commitment())
                {
                    return Err(malformed("World source descriptor disagrees with its original Native schema or target"));
                }
                match recorded.target() {
                    Target::Empty => {
                        if state.commit.is_some() || descriptor.visibility_commitment() != [0; 32] {
                            return Err(Refusal::Malformed);
                        }
                    }
                    Target::Canonical(target) => {
                        let index = state.commit.as_deref().ok_or(Refusal::Malformed)?;
                        if target.receipt() != &index.commit
                            || target.position() != index.position
                            || target.artifact_digest() != &index.payload_digest
                            || target.roots() != &index.root
                        {
                            return Err(Refusal::Malformed);
                        }
                        // This is DATA eligibility only. Actual selected root,
                        // visibility and original body admission still precede
                        // Native/World operational capability issuance.
                    }
                }
                Ok((descriptor.branch_id().clone(), state.clone()))
            }
            Source::Navigated { prior, selected } => {
                let (branch, before) = self.source(fold, prior)?;
                let (_, target) = self.source(fold, selected)?;
                let commit = target.commit.as_deref().ok_or(Refusal::Malformed)?;
                let generation = before
                    .generation
                    .checked_advance()
                    .map_err(|_| Refusal::Malformed)?;
                let truth = before
                    .truth
                    .as_u64()
                    .checked_add(1)
                    .ok_or(Refusal::Malformed)?;
                let key = ObservationKey::live(
                    &branch,
                    generation,
                    contracts::branch::version::RelationalBranchVersion::new(truth),
                    commit.commit.commit_id,
                );
                // The step the fold saw, or the state it left when it never ran.
                match fold.observations.get(&key) {
                    Some(after) if !after.removed => Ok((branch, after.clone())),
                    _ => Ok((branch, before)),
                }
            }
            Source::Published(coordinates) => {
                let state = fold
                    .canonical
                    .get(&coordinates.commit())
                    .ok_or(Refusal::Malformed)?;
                let index = state.commit.as_deref().ok_or(Refusal::Malformed)?;
                if index.position != coordinates.position()
                    || &index.payload_digest != coordinates.digest().bytes()
                {
                    return Err(Refusal::Malformed);
                }
                Ok((index.commit.branch_id.clone(), state.clone()))
            }
        }
    }
}
