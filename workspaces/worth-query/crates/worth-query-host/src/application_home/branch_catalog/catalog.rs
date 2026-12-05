//! Creating, listing, observing and deleting named branches.

use std::num::NonZeroUsize;

use worth_proof::ReferenceMoveKind;
use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_query_execution::facade::application_home_integration::{
    create_named_branch, create_retained_branch, disclose_head, home_product_branch,
    home_world_ports, observe_branch_revision, EnvironmentGovernance as _,
    WorthQueryBranchCatalogDenial,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_runtime_world::facade::{
    InstalledProductBranchMetadata, ProductBranchIncarnation, ProductBranchObservation,
    RuntimeWorldServiceDenial, TagName,
};

use super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::decision::{operate, BranchOperation};
use super::{BranchAbility, BranchDenial, BranchName, ProductRevision};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

/// One live branch and its head. It serializes for display: the branch is
/// shown by ordinal and never deserializes back into a branch selector.
#[derive(Clone, Debug, serde::Serialize)]
pub struct BranchEntry {
    name: String,
    #[serde(serialize_with = "branch_ordinal")]
    branch: WorthQueryProductBranch,
    revision: ProductRevision,
    commit_generation: u64,
    serving: bool,
}

fn branch_ordinal<S: serde::Serializer>(
    branch: &WorthQueryProductBranch,
    out: S,
) -> Result<S::Ok, S::Error> {
    out.serialize_u64(branch.occurrence_ordinal())
}

impl BranchEntry {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub const fn branch(&self) -> WorthQueryProductBranch {
        self.branch
    }

    pub const fn revision(&self) -> ProductRevision {
        self.revision
    }

    /// The topological generation of the head commit.
    pub const fn commit_generation(&self) -> u64 {
        self.commit_generation
    }

    /// Whether the Home serves this branch.
    pub const fn is_serving(&self) -> bool {
        self.serving
    }
}

/// Branches in name order.
#[derive(Clone, Debug)]
pub struct BranchPage {
    branches: Vec<BranchEntry>,
    next_after: Option<String>,
}

impl BranchPage {
    pub fn branches(&self) -> &[BranchEntry] {
        &self.branches
    }

    /// The name to continue after, while there are more.
    pub fn next_after(&self) -> Option<&str> {
        self.next_after.as_deref()
    }
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Create `name` at a revision of `from` that is still retained. The branch
    /// starts unprotected and stays until it is deleted.
    pub fn create_branch(
        &self,
        from: WorthQueryProductBranch,
        name: &BranchName,
        at_revision: ProductRevision,
    ) -> Result<BranchEntry, BranchDenial> {
        operate(self.session, |operation| {
            operation.audited(
                BranchAuditOperation::CreateBranch,
                BranchLabel::Named(name.as_str()),
                || {
                    operation.require(BranchAbility::CreateBranch)?;
                    let _turn = self.session.home.environments().lifecycle();
                    operation.refuse_fork_branch(from)?;
                    if operation.installed(name.as_str())?.is_some() {
                        return Err(BranchDenial::BranchAlreadyExists);
                    }
                    let head = operation.observe(from)?;
                    super::admit_branch_from(operation.graph, operation.execution, &head)?;
                    let at_head = match operation
                        .branch_port()
                        .frontier_tag(head.lifecycle_incarnation())?
                    {
                        Some(tag) if tag.product_revision() == at_revision.get() => true,
                        Some(_) => {
                            return Err(WorthQueryBranchCatalogDenial::HistoryUnavailable.into())
                        }
                        None => head.reference_generation().get() == at_revision.get(),
                    };
                    let (graph, phase, execution) =
                        (operation.graph, operation.phase, operation.execution);
                    let source = if at_head {
                        head
                    } else {
                        observe_branch_revision(graph, execution, from, at_revision.get())?
                    };
                    let created = if at_head {
                        create_named_branch(graph, phase, execution, from, name.as_str())?
                    } else {
                        create_retained_branch(graph, phase, execution, &source, name.as_str())?
                    };
                    let branch = home_product_branch(created);
                    let observed = operation.observe(branch)?;
                    let parent = observed.parent_commit();
                    if parent != Some(source.selected_commit()) {
                        // The source moved before the branch was cut from it. A held
                        // observation would keep the history the close releases.
                        drop(observed);
                        operation.close_unwanted(branch)?;
                        return Err(BranchDenial::Moved);
                    }
                    operation
                        .settled_reference(BranchAuditOperation::CreateBranch.code(), &observed);
                    Ok(operation.entry(&observed))
                },
            )
        })
    }

    /// The live branches after `after` in name order. Tags and the branches of
    /// forks are not among them.
    pub fn list_branches(
        &self,
        after: Option<&str>,
        limit: NonZeroUsize,
    ) -> Result<BranchPage, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            let environments = self.session.home.environments();
            let mut listed: Vec<_> = operation
                .installed_branches()?
                .into_iter()
                .filter(|branch| {
                    let name = branch.branch_identity().name();
                    !branch.is_archived()
                        && TagName::of_reference(name).is_none()
                        && environments.environment(name.as_str()).is_none()
                        && after.is_none_or(|after| name.as_str() > after)
                })
                .collect();
            listed.sort_by(|a, b| a.branch_identity().cmp(b.branch_identity()));
            let more = listed.len() > limit.get();
            listed.truncate(limit.get());
            let branches = listed
                .iter()
                .map(|branch| {
                    let branch = home_product_branch(branch.lifecycle_incarnation());
                    Ok(operation.entry(&operation.observe(branch)?))
                })
                .collect::<Result<Vec<_>, BranchDenial>>()?;
            Ok(BranchPage {
                next_after: branches
                    .last()
                    .filter(|_| more)
                    .map(|branch: &BranchEntry| branch.name.clone()),
                branches,
            })
        })
    }

    /// The live branch of this name, without listing any other. A tag and a branch
    /// of a fork are none.
    pub fn branch(&self, name: &BranchName) -> Result<Option<BranchEntry>, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            let live = operation.metadata(name.as_str())?;
            let Some(live) = live.filter(|found| !found.is_archived()) else {
                return Ok(None);
            };
            let environments = self.session.home.environments();
            if environments.environment(name.as_str()).is_some() {
                return Ok(None);
            }
            let branch = home_product_branch(live.lifecycle_incarnation());
            Ok(Some(operation.entry(&operation.observe(branch)?)))
        })
    }

    /// Delete a branch with delete authority and whole-product disclosure.
    /// The branch must satisfy retirement protection and settle its Query work.
    pub fn delete_branch(&self, name: &BranchName) -> Result<(), BranchDenial> {
        operate(self.session, |operation| {
            operation.audited(
                BranchAuditOperation::DeleteBranch,
                BranchLabel::Named(name.as_str()),
                || {
                    operation.require(BranchAbility::DeleteBranch)?;
                    operation.admit_reading()?;
                    let occurrence = operation
                        .installed(name.as_str())?
                        .ok_or(BranchDenial::NotFound)?;
                    let branch = home_product_branch(occurrence);
                    operation.refuse_fork_branch(branch)?;
                    if operation.graph.current_world() == branch {
                        return Err(BranchDenial::ServingBranch);
                    }
                    let head = operation.observe(branch)?;
                    let decided = operation.decide(
                        &head,
                        ReferenceMoveKind::Retire,
                        name.as_str().as_bytes(),
                    )?;
                    // A held observation would keep the history the close releases.
                    drop(head);
                    operation
                        .graph
                        .on_branch(branch)
                        .close_admitted(operation.phase, &decided, || {
                            self.session.home.holds().release_branch_holds(branch);
                        })
                        .map(drop)
                        .map_err(BranchDenial::from)
                },
            )
        })
    }

    /// Whether this branch occurrence has Query work that must settle locally.
    /// Requires whole-product branch disclosure.
    pub fn has_open_obligations(
        &self,
        branch: WorthQueryProductBranch,
    ) -> Result<bool, BranchDenial> {
        operate(self.session, |operation| {
            operation.admit_reading()?;
            operation.refuse_fork_branch(branch)?;
            let observed = operation.observe(branch)?;
            Ok(worth_query_execution::facade::application_home_integration::branch_obligations_open(
                operation.graph,
                &observed,
            ))
        })
    }

    pub fn observe(&self, branch: WorthQueryProductBranch) -> Result<BranchEntry, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            operation.refuse_fork_branch(branch)?;
            Ok(operation.entry(&operation.observe(branch)?))
        })
    }

    /// The value a branch's head commit is disclosed as. It grants nothing.
    pub fn disclose_head(
        &self,
        branch: WorthQueryProductBranch,
    ) -> Result<HistoryRefValue, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            operation.refuse_fork_branch(branch)?;
            let head = operation.observe(branch)?;
            Ok(disclose_head(operation.graph, operation.execution, &head)?)
        })
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    pub(super) fn entry(&self, observed: &ProductBranchObservation) -> BranchEntry {
        let branch = home_product_branch(observed.lifecycle_incarnation());
        BranchEntry {
            name: observed.branch_identity().name().as_str().to_owned(),
            branch,
            revision: ProductRevision(observed.reference_generation().get()),
            commit_generation: observed.commit_generation(),
            serving: self.graph.current_world() == branch,
        }
    }

    pub(super) fn installed_branches(
        &self,
    ) -> Result<Vec<InstalledProductBranchMetadata>, BranchDenial> {
        home_world_ports(self.graph)
            .observation_port()
            .installed_product_branches(self.execution)
            .map(|installed| installed.branches().to_vec())
            .map_err(BranchDenial::Inventory)
    }

    pub(super) fn installed(
        &self,
        name: &str,
    ) -> Result<Option<ProductBranchIncarnation>, BranchDenial> {
        let found = self.metadata(name)?;
        Ok(found.map(|branch| branch.lifecycle_incarnation()))
    }

    fn metadata(&self, name: &str) -> Result<Option<InstalledProductBranchMetadata>, BranchDenial> {
        let found = self.branch_port().installed_product_branch(name);
        found.map_err(|unavailable| {
            BranchDenial::Inventory(RuntimeWorldServiceDenial::OwnerUnavailable(unavailable))
        })
    }

    pub(super) fn refuse_fork_branch(
        &self,
        branch: WorthQueryProductBranch,
    ) -> Result<(), BranchDenial> {
        if self.session.home.environments().governs(self.graph, branch) {
            return Err(BranchDenial::ForkConfined);
        }
        Ok(())
    }

    pub(super) fn close_unwanted(
        &self,
        branch: WorthQueryProductBranch,
    ) -> Result<(), BranchDenial> {
        self.graph
            .on_branch(branch)
            .close(self.phase)
            .map(drop)
            .map_err(BranchDenial::from)
    }
}
