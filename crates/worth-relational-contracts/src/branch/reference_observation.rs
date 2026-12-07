use std::fmt::Write as _;
use worth_foundational::{
    FoundationalBranchComparisonBasis, FoundationalBranchForkBasis, FoundationalBranchId,
    FoundationalBranchIdConstructionDenial, FoundationalBranchReferenceGeneration,
    FoundationalBranchReferenceObservation, FoundationalBranchTarget,
};

use super::super::target::RelationalBranchTarget;

/// Exact descriptive branch-reference observation, not a repeatable-read artifact.
pub type RelationalBranchReferenceObservation =
    FoundationalBranchReferenceObservation<RelationalBranchTarget>;
pub type RelationalBranchForkBasis = FoundationalBranchForkBasis<RelationalBranchTarget>;
pub type RelationalBranchComparisonBasis =
    FoundationalBranchComparisonBasis<RelationalBranchTarget>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationalBranchObservationConstructionDenial {
    InvalidBranchId(FoundationalBranchIdConstructionDenial),
    EmptyBranchName,
    RuntimeInstanceMismatch {
        observation_runtime_instance_id: u64,
        target_runtime_instance_id: u64,
    },
    ForkProvenanceMismatch,
    RetentionUnavailable,
}

/// Lower an owner branch name into the shared exact observation grammar.
pub fn relational_branch_observation(
    runtime_instance_id: u64,
    branch_name: impl AsRef<str>,
    target: FoundationalBranchTarget<RelationalBranchTarget>,
    generation: FoundationalBranchReferenceGeneration,
) -> Result<RelationalBranchReferenceObservation, RelationalBranchObservationConstructionDenial> {
    let branch_name = branch_name.as_ref();
    if branch_name.trim().is_empty() {
        return Err(RelationalBranchObservationConstructionDenial::EmptyBranchName);
    }
    if let FoundationalBranchTarget::Basis(target) = &target
        && target.runtime_instance_id() != runtime_instance_id
    {
        return Err(
            RelationalBranchObservationConstructionDenial::RuntimeInstanceMismatch {
                observation_runtime_instance_id: runtime_instance_id,
                target_runtime_instance_id: target.runtime_instance_id(),
            },
        );
    }
    let branch_id = FoundationalBranchId::new(relational_branch_reference_name(
        runtime_instance_id,
        branch_name,
    ))?;
    Ok(RelationalBranchReferenceObservation::new(
        branch_id, target, generation,
    ))
}

/// The reference-observation name of `branch_name` in one Relational runtime.
pub fn relational_branch_reference_name(runtime_instance_id: u64, branch_name: &str) -> String {
    let runtime_digits = runtime_instance_id
        .checked_ilog10()
        .map_or(1, |digits| digits as usize + 1);
    let length = "relational//"
        .len()
        .checked_add(runtime_digits)
        .and_then(|length| length.checked_add(branch_name.len()))
        .expect("relational branch identity length exceeds usize");
    let mut name = String::with_capacity(length);
    write!(&mut name, "relational/{runtime_instance_id}/{branch_name}")
        .expect("writing a branch identity into String cannot fail");
    name
}

impl From<FoundationalBranchIdConstructionDenial>
    for RelationalBranchObservationConstructionDenial
{
    fn from(denial: FoundationalBranchIdConstructionDenial) -> Self {
        Self::InvalidBranchId(denial)
    }
}
