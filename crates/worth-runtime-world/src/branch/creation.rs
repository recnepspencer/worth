#[path = "creation/plan.rs"]
mod plan;

#[path = "creation/lowered.rs"]
mod lowered;
mod retained_source;
pub(crate) use retained_source::BranchCreationSourceKind;
pub use retained_source::{
    RetainedProductBranchCreationSource, RuntimeWorldRetainedBranchAdmissionDenial,
};

pub use plan::{
    ProductBranchCreationPlans, RelationalBranchCreationPlan, SignalBranchCreationPlan,
};

pub(crate) use lowered::LoweredBranchCreationPlan;

use super::name::{ProductBranchName, ProductBranchNameDenial};

/// Explicit branch-creation meaning. A name is never promoted to a branch
/// identity without the Runtime World owner issuing that identity.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use = "a creation intent is submitted or dropped"]
pub struct ProductBranchCreationIntent {
    name: ProductBranchName,
    plans: Option<ProductBranchCreationPlans>,
    workspace_gesture: bool,
}

/// Why a branch was created, retained with the reference through readmission.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProductBranchPurpose {
    #[default]
    Ordinary,
    WorkspaceGesture {
        parent_ordinal: u64,
    },
}

impl ProductBranchCreationIntent {
    pub fn for_workspace_gesture(mut self) -> Self {
        self.workspace_gesture = true;
        self
    }

    pub(crate) fn purpose(&self, source: &super::ProductBranchObservation) -> ProductBranchPurpose {
        if self.workspace_gesture {
            ProductBranchPurpose::WorkspaceGesture {
                parent_ordinal: source.lifecycle_incarnation().ordinal(),
            }
        } else {
            ProductBranchPurpose::Ordinary
        }
    }

    /// Bootstrap form: names the root product reference. It carries no source
    /// and no component postures, so it cannot create a branch from a source.
    pub fn named(name: impl Into<String>) -> Result<Self, ProductBranchNameDenial> {
        Ok(Self {
            name: ProductBranchName::try_new(name)?,
            plans: None,
            workspace_gesture: false,
        })
    }

    /// Creation-from-source form: exactly one explicit posture per component.
    pub fn from_source(
        name: impl Into<String>,
        plans: ProductBranchCreationPlans,
    ) -> Result<Self, ProductBranchNameDenial> {
        Ok(Self {
            name: ProductBranchName::try_new(name)?,
            plans: Some(plans),
            workspace_gesture: false,
        })
    }

    pub fn name(&self) -> &ProductBranchName {
        &self.name
    }

    pub fn plans(&self) -> Option<&ProductBranchCreationPlans> {
        self.plans.as_ref()
    }

    pub(crate) fn into_parts(self) -> (ProductBranchName, Option<ProductBranchCreationPlans>) {
        (self.name, self.plans)
    }
}

#[cfg(test)]
#[path = "creation_tests.rs"]
mod tests;
