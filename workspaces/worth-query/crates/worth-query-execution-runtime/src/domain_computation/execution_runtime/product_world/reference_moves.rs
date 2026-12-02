//! Query decides who may move a protected reference; World judges the move.
use worth_proof::{
    AdmittedReferenceMove, InstalledReferenceMoveAuthority, InstalledReferenceMoveOwner,
    ReferenceMoveDecision,
};

impl super::WorthQueryProductRuntime {
    /// Issue a decision whose abilities the caller has just established for its
    /// principal. World accepts it only from this runtime.
    pub fn decide_reference_move(&self, decision: ReferenceMoveDecision) -> AdmittedReferenceMove {
        let owner = self
            .fields()
            .root_identity
            .reference_moves
            .get_or_init(InstalledReferenceMoveOwner::fresh);
        // The World keeps the first authority it is given, which is this one.
        self.fields()
            .owner
            .branch_port()
            .install_reference_move_authority(owner.authority());
        owner.admit_move(decision)
    }

    /// The move authority this runtime installed in the World, once it has
    /// decided a move. A settlement's producer coupling is judged against it.
    pub fn reference_move_authority(&self) -> Option<InstalledReferenceMoveAuthority> {
        self.fields()
            .root_identity
            .reference_moves
            .get()
            .map(InstalledReferenceMoveOwner::authority)
    }
}
