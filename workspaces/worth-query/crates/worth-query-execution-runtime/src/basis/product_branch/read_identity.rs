use worth_runtime_world::facade::{
    CompositeBasisKey, CompositeCommitIdentity, ProductBranchIdentity, ProductBranchIncarnation,
    ProductBranchObservation, ProductBranchReferenceGeneration, ProductBranchReferenceSnapshot,
};

/// Describes the exact World occurrence used by a read. It carries no live
/// admission or publication authority and retains no owner resources.
/// Equality preserves every observation axis: World validates that the
/// snapshot owner equals the owner embedded in its branch, incarnation,
/// commit and basis when issuing `ProductBranchReferenceSnapshot`.
#[derive(Clone, Eq, PartialEq)]
pub struct WorthQueryProductBranchReadIdentity {
    position: super::read_position::WorthQueryProductBranchReadPosition,
    basis: CompositeBasisKey,
    output_history_cutoff: Option<worth_relational::facade::history::CommitId>,
}

impl std::fmt::Debug for WorthQueryProductBranchReadIdentity {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryProductBranchReadIdentity")
            .field("branch", self.position.branch())
            .field("incarnation", &self.position.incarnation())
            .field("generation", &self.position.generation())
            .field("commit", self.position.commit())
            .field("basis", &self.basis)
            .finish()
    }
}

impl WorthQueryProductBranchReadIdentity {
    pub fn position(&self) -> &super::read_position::WorthQueryProductBranchReadPosition {
        &self.position
    }

    pub fn matches_observation(&self, observation: &ProductBranchObservation) -> bool {
        let Self {
            position,
            basis,
            output_history_cutoff: _,
        } = self;
        position.matches_observation(observation) && basis == observation.basis().identity()
    }

    /// Compare every retained axis without constructing an owned identity.
    pub(crate) fn matches_exact_observation(&self, observation: &ProductBranchObservation) -> bool {
        let Self {
            position,
            basis,
            output_history_cutoff,
        } = self;
        position.matches_observation(observation)
            && basis == observation.basis().identity()
            && *output_history_cutoff == observation.output_history_cutoff()
    }

    pub fn same_branch_occurrence_observation(
        &self,
        observation: &ProductBranchObservation,
    ) -> bool {
        self.position.branch() == observation.branch_identity()
            && self.position.incarnation() == observation.lifecycle_incarnation()
    }

    /// Project the actual performed head without retaining its snapshot or commit.
    pub fn from_reference_snapshot(snapshot: &ProductBranchReferenceSnapshot) -> Self {
        Self {
            position:
                super::read_position::WorthQueryProductBranchReadPosition::from_reference_snapshot(
                    snapshot,
                ),
            basis: snapshot.basis().identity().clone(),
            output_history_cutoff: snapshot.output_history_cutoff(),
        }
    }

    pub fn from_observation(observation: &ProductBranchObservation) -> Self {
        Self {
            position: super::read_position::WorthQueryProductBranchReadPosition::from_observation(
                observation,
            ),
            basis: observation.basis().identity().clone(),
            output_history_cutoff: observation.output_history_cutoff(),
        }
    }

    pub fn branch_identity(&self) -> &ProductBranchIdentity {
        self.position.branch()
    }
    pub fn product_branch(&self) -> super::WorthQueryProductBranch {
        super::WorthQueryProductBranch::from_occurrence(self.position.incarnation())
    }
    pub fn lifecycle_incarnation(&self) -> ProductBranchIncarnation {
        self.position.incarnation()
    }
    pub fn reference_generation(&self) -> ProductBranchReferenceGeneration {
        self.position.generation()
    }
    pub fn selected_commit(&self) -> &CompositeCommitIdentity {
        self.position.commit()
    }
    pub fn composite_basis_identity(&self) -> &CompositeBasisKey {
        &self.basis
    }

    pub fn output_history_cutoff(&self) -> Option<worth_relational::facade::history::CommitId> {
        self.output_history_cutoff
    }

    pub fn same_branch_occurrence(&self, other: &Self) -> bool {
        self.position.branch() == other.position.branch()
            && self.position.incarnation() == other.position.incarnation()
    }
}

mod court_doors_for_test;
