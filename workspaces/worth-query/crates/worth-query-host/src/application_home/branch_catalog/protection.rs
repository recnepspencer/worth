//! Protecting branches, and advancing a protected one.

use worth_execution::ExecutionRequest;
use worth_proof::ReferenceMoveKind;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_home_integration::{
        admit_reference_move, fast_forward_product_root, home_world_ports,
    },
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    product::WorthQueryProductBranch,
};
use worth_runtime_world::facade::{
    BranchProtection, BranchProtectionState, ProductBranchObservation, WorkspaceCustodyMode,
};

use super::audit_trail::{AuditedOutcome, BranchAuditOperation, BranchLabel};
use super::decision::{operate, BranchOperation};
use super::{BranchAbility, BranchDenial, ProductRevision};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Replace a branch's rules. The change is recorded with its principal, and
    /// every permit decided under the earlier rules is void. Any rule makes the
    /// branch shared: it refuses undo, and a redo it was holding is released.
    pub fn set_protection(
        &self,
        branch: WorthQueryProductBranch,
        rules: BranchProtection,
    ) -> Result<BranchProtectionState, BranchDenial> {
        operate(self.session, |operation| {
            let label = BranchLabel::Branch(branch);
            operation.audited(BranchAuditOperation::SetProtection, label, || {
                operation.require(BranchAbility::AdministerBranchProtection)?;
                operation.refuse_fork_branch(branch)?;
                let _turn = self.session.home.environments().lifecycle();
                let head = operation.observe(branch)?;
                refuse_review_reference(&head)?;
                let decided = operation.decide(
                    &head,
                    ReferenceMoveKind::Administer,
                    &rules.bits().to_le_bytes(),
                )?;
                let branch = head.lifecycle_incarnation().ordinal();
                let target = admit_reference_move(operation.graph, head, &decided)?;
                let port = operation.branch_port();
                let state = port.set_branch_protection(operation.execution, &target, rules)?;
                if rules.custody_mode() == WorkspaceCustodyMode::Shared {
                    // A shared branch takes no redo: its pinned tip is released.
                    operation.release_redo_tip(branch)?;
                }
                Ok(state)
            })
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
    /// The caller needs Merge authority and whole-product disclosure. Both
    /// branches must settle their Query work. The candidate keeps its own
    /// grants and inherits the serving branch's protection.
    pub fn fast_forward(
        &self,
        candidate: WorthQueryProductBranch,
        revision: ProductRevision,
    ) -> Result<WorthQueryProductBranch, BranchDenial> {
        let home = self.session.home().ok_or(BranchDenial::ServingBranch)?;
        operate(self.session, |operation| {
            let label = BranchLabel::Branch(operation.graph.current_world());
            let advanced = operation.audited(BranchAuditOperation::FastForward, label, || {
                operation
                    .fast_forward(home, candidate, revision)
                    .map(|replaced| FastForwarded { replaced, revision })
            });
            advanced.map(|advanced| advanced.replaced)
        })
    }
}

/// A fast-forward, as its audit records it: the revision the serving branch
/// took, and the branch it replaced.
struct FastForwarded {
    replaced: WorthQueryProductBranch,
    revision: ProductRevision,
}

impl AuditedOutcome for FastForwarded {
    fn audited_revision(&self) -> Option<ProductRevision> {
        Some(self.revision)
    }
}

impl AuditedOutcome for BranchProtectionState {
    fn audited_revision(&self) -> Option<ProductRevision> {
        None
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// Judge both references while the Home lifecycle turn excludes policy changes.
    pub(super) fn admit_merge_protection(
        &self,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> Result<(), BranchDenial> {
        self.admit_merge_source(source)?;
        self.admit_merge_target(target)
    }

    pub(super) fn admit_merge_target(
        &self,
        target: &ProductBranchObservation,
    ) -> Result<(), BranchDenial> {
        if self.protection_rules(target)?.forbids_merge_into() {
            return Err(BranchDenial::MergeTargetForbidden);
        }
        Ok(())
    }

    pub(super) fn admit_merge_source(
        &self,
        source: &ProductBranchObservation,
    ) -> Result<(), BranchDenial> {
        if origin_protection(self.graph, self.execution, source)?.forbids_merge_as_source() {
            return Err(BranchDenial::MergeSourceForbidden);
        }
        Ok(())
    }

    fn protection_rules(
        &self,
        branch: &ProductBranchObservation,
    ) -> Result<BranchProtection, BranchDenial> {
        Ok(self
            .branch_port()
            .branch_protection(branch.lifecycle_incarnation())?
            .rules)
    }

    fn fast_forward(
        &self,
        home: &crate::application_home::WorthQueryApplicationHome<P::Schema, P>,
        candidate: WorthQueryProductBranch,
        revision: ProductRevision,
    ) -> Result<WorthQueryProductBranch, BranchDenial> {
        self.admit_whole()?;
        self.refuse_fork_branch(candidate)?;
        let _turn = self.session.home.environments().lifecycle();
        let _root_change = home.lock_root_change();
        let root = self.observe(self.graph.current_world())?;
        let target = self.observe(candidate)?;
        refuse_review_reference(&target)?;
        self.admit_merge_protection(&root, &target)?;
        if target.reference_generation().get() != revision.get() {
            return Err(BranchDenial::Moved);
        }
        let draft = target.selected_commit().ordinal().to_le_bytes();
        let decided = self.decide(&root, ReferenceMoveKind::FastForward, &draft)?;
        let replaced = fast_forward_product_root(
            self.graph,
            candidate,
            target.selected_commit(),
            &decided,
            self.phase,
        )
        .map_err(BranchDenial::from)?;
        // The serving head moved past the replaced branch: its redo is gone.
        self.release_redo_tip(root.lifecycle_incarnation().ordinal())?;
        self.settled_reference(BranchAuditOperation::FastForward.code(), &target);
        Ok(replaced)
    }
}

/// Check the same origin rule for a named branch and an environment fork.
/// The caller holds the Home lifecycle turn through creation.
pub(crate) fn admit_branch_from<Schema: ApplicationSchema>(
    graph: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    source: &ProductBranchObservation,
) -> Result<(), BranchDenial> {
    if origin_protection(graph, execution, source)?.forbids_branch_from() {
        return Err(BranchDenial::BranchFromForbidden);
    }
    Ok(())
}

fn origin_protection<Schema: ApplicationSchema>(
    graph: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    source: &ProductBranchObservation,
) -> Result<BranchProtection, BranchDenial> {
    let ports = home_world_ports(graph);
    let branch = ports.branch_port();
    let mut occurrence = source.lifecycle_incarnation();
    if let Some(mut tag) = branch.frontier_tag(occurrence)? {
        let installed = ports
            .observation_port()
            .installed_product_branches(execution)
            .map_err(BranchDenial::Inventory)?;
        while let Some(origin) = installed
            .branches()
            .iter()
            .map(|metadata| metadata.lifecycle_incarnation())
            .find(|origin| origin.ordinal() == tag.tagged_ref())
        {
            occurrence = origin;
            let Some(parent) = branch.frontier_tag(origin)? else {
                break;
            };
            tag = parent;
        }
    }
    Ok(branch.branch_protection(occurrence)?.rules)
}

fn refuse_review_reference(head: &ProductBranchObservation) -> Result<(), BranchDenial> {
    if head
        .branch_identity()
        .name()
        .as_str()
        .starts_with(super::REVIEW_BRANCH_PREFIX)
    {
        return Err(BranchDenial::ReservedName);
    }
    Ok(())
}
