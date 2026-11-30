//! Protecting branches, and advancing a protected one.

use worth_proof::ReferenceMoveKind;
use worth_query_execution::facade::{
    application_home_integration::{admit_reference_move, fast_forward_product_root},
    product::WorthQueryProductBranch,
};
use worth_runtime_world::facade::{BranchProtection, BranchProtectionState};

use super::decision::operate;
use super::{BranchAbility, BranchDenial, ProductRevision};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Replace a branch's rules. The change is recorded with its principal, and
    /// every permit decided under the earlier rules is void.
    pub fn set_protection(
        &self,
        branch: WorthQueryProductBranch,
        rules: BranchProtection,
    ) -> Result<BranchProtectionState, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::AdministerBranchProtection)?;
            operation.refuse_fork_branch(branch)?;
            let head = operation.observe(branch)?;
            let decided =
                operation.decide(&head, ReferenceMoveKind::Administer, &[rules.bits()])?;
            let target = admit_reference_move(operation.graph, head, &decided)?;
            Ok(operation.branch_port().set_branch_protection(
                operation.execution,
                &target,
                rules,
            )?)
        })
    }

    pub fn protection(
        &self,
        branch: WorthQueryProductBranch,
    ) -> Result<BranchProtectionState, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            let head = operation.observe(branch)?;
            Ok(operation
                .branch_port()
                .branch_protection(head.lifecycle_incarnation())?)
        })
    }

    /// Advance the serving branch to `candidate` at `revision`, which must descend
    /// from it by first parents, and return the branch it replaced. No commit is
    /// written.
    ///
    /// The caller needs the Merge ability on the serving branch, protected or
    /// not: the candidate's own grants serve from then on. A protected serving
    /// branch hands its protection to the candidate, which keeps its own.
    pub fn fast_forward(
        &self,
        candidate: WorthQueryProductBranch,
        revision: ProductRevision,
    ) -> Result<WorthQueryProductBranch, BranchDenial> {
        let home = self.session.home().ok_or(BranchDenial::ServingBranch)?;
        operate(self.session, |operation| {
            operation.require(BranchAbility::Merge)?;
            operation.refuse_fork_branch(candidate)?;
            let _root_change = home.lock_root_change();
            let root = operation.observe(operation.graph.current_world())?;
            let target = operation.observe(candidate)?;
            if target.reference_generation().get() != revision.get() {
                return Err(BranchDenial::Moved);
            }
            let draft = target.selected_commit().ordinal().to_le_bytes();
            let decided = operation.decide(&root, ReferenceMoveKind::FastForward, &draft)?;
            fast_forward_product_root(
                operation.graph,
                candidate,
                target.selected_commit(),
                &decided,
                operation.phase,
            )
            .map_err(BranchDenial::FastForward)
        })
    }
}
