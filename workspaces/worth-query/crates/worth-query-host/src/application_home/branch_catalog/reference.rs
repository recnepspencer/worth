//! Resolving names, tags and disclosed history to a product revision.

use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_query_execution::facade::{
    application_home_integration::{
        disclose_head, disclose_tagged, home_product_branch, observe_ancestor,
        observe_branch_commit, resolve_history_reference, WorthQueryBranchCatalogDenial,
    },
    product::WorthQueryProductBranch,
};
use worth_runtime_world::facade::{
    CompositeCommitIdentity as CommitId, FrontierTag, ProductBranchObservation, TagName,
};

use super::decision::{operate, BranchOperation};
use super::{tagged_branch, BranchAbility, BranchDenial, BranchName, ProductRevision};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

/// What to resolve.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RefSpec {
    /// A branch's head, by the branch itself. The serving branch has no name.
    Head(WorthQueryProductBranch),
    Branch(BranchName),
    Tag(TagName),
    /// A commit disclosed from the session's branch.
    History(HistoryRefValue),
    /// A commit of the session's branch, or one that branch has merged. Beside
    /// another reference, as a merge's base is, it may be that one's instead.
    Commit(CommitId),
}

/// One exact product revision. It grants no read of it.
#[derive(Clone, Debug)]
pub struct ResolvedRef {
    branch: WorthQueryProductBranch,
    revision: ProductRevision,
    commit_generation: u64,
    disclosed: HistoryRefValue,
    tag: Option<FrontierTag>,
}

impl ResolvedRef {
    pub const fn branch(&self) -> WorthQueryProductBranch {
        self.branch
    }

    /// The branch's revision; a tag's is the one it was bound at.
    pub const fn revision(&self) -> ProductRevision {
        self.revision
    }

    pub const fn commit_generation(&self) -> u64 {
        self.commit_generation
    }

    pub const fn disclosed(&self) -> HistoryRefValue {
        self.disclosed
    }

    pub const fn tag(&self) -> Option<&FrontierTag> {
        self.tag.as_ref()
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// The commit a reference names now.
    pub(super) fn observe_ref(
        &self,
        spec: &RefSpec,
    ) -> Result<ProductBranchObservation, BranchDenial> {
        let (graph, execution) = (self.graph, self.execution);
        match spec {
            RefSpec::Head(branch) => {
                self.refuse_fork_branch(*branch)?;
                self.observe(*branch)
            }
            RefSpec::Branch(name) => {
                let occurrence = self
                    .installed(name.as_str())?
                    .ok_or(BranchDenial::NotFound)?;
                self.observe(home_product_branch(occurrence))
            }
            RefSpec::Tag(name) => self.observe(tagged_branch(graph, execution, name)?),
            RefSpec::History(reference) => {
                let branch = self.session.branch();
                Ok(resolve_history_reference(
                    graph, execution, branch, *reference,
                )?)
            }
            RefSpec::Commit(commit) => {
                let head = self.observe(self.session.branch())?;
                Ok(observe_ancestor(graph, execution, &head, commit)?)
            }
        }
    }

    /// The commits two references name now. A commit's identity is looked for in
    /// the history of the other reference, and then in the session's branch's.
    pub(super) fn observe_refs(
        &self,
        one: &RefSpec,
        other: &RefSpec,
    ) -> Result<(ProductBranchObservation, ProductBranchObservation), BranchDenial> {
        match (one, other) {
            (
                RefSpec::Commit(commit),
                RefSpec::Head(_) | RefSpec::Branch(_) | RefSpec::Tag(_) | RefSpec::History(_),
            ) => {
                let other = self.observe_ref(other)?;
                Ok((self.observe_beside(&other, commit)?, other))
            }
            (
                RefSpec::Head(_) | RefSpec::Branch(_) | RefSpec::Tag(_) | RefSpec::History(_),
                RefSpec::Commit(commit),
            ) => {
                let one = self.observe_ref(one)?;
                let other = self.observe_beside(&one, commit)?;
                Ok((one, other))
            }
            _ => Ok((self.observe_ref(one)?, self.observe_ref(other)?)),
        }
    }

    pub(super) fn observe_beside(
        &self,
        head: &ProductBranchObservation,
        commit: &CommitId,
    ) -> Result<ProductBranchObservation, BranchDenial> {
        match observe_ancestor(self.graph, self.execution, head, commit) {
            Ok(observed) => Ok(observed),
            Err(WorthQueryBranchCatalogDenial::NotAnAncestor) => {
                self.observe_ref(&RefSpec::Commit(*commit))
            }
            Err(cause) => Err(cause.into()),
        }
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// The commit a name names now. Which commits a branch retains depends on
    /// everything written to it, so a disclosed one is not looked for.
    pub(super) fn observe_named(
        &self,
        spec: &RefSpec,
    ) -> Result<ProductBranchObservation, BranchDenial> {
        match spec {
            RefSpec::Head(_) | RefSpec::Branch(_) | RefSpec::Tag(_) => {
                let observed = self.observe_ref(spec)?;
                self.refuse_fork_branch(home_product_branch(observed.lifecycle_incarnation()))?;
                Ok(observed)
            }
            RefSpec::History(_) | RefSpec::Commit(_) => Err(BranchDenial::HistoryNotDisclosed),
        }
    }

    /// The commit a reference names, where a tag names the one it was cut from.
    pub(super) fn observe_commit(
        &self,
        spec: &RefSpec,
    ) -> Result<ProductBranchObservation, BranchDenial> {
        let observed = self.observe_ref(spec)?;
        self.refuse_fork_branch(home_product_branch(observed.lifecycle_incarnation()))?;
        match spec {
            RefSpec::Head(_) | RefSpec::Branch(_) | RefSpec::History(_) | RefSpec::Commit(_) => {
                Ok(observed)
            }
            RefSpec::Tag(_) => {
                let (graph, execution) = (self.graph, self.execution);
                let tag = home_product_branch(observed.lifecycle_incarnation());
                let tagged = disclose_tagged(graph, execution, &observed)?;
                Ok(resolve_history_reference(graph, execution, tag, tagged)?)
            }
        }
    }
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    pub fn resolve_ref(&self, spec: &RefSpec) -> Result<ResolvedRef, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            let (graph, execution) = (operation.graph, operation.execution);
            let observed = match spec {
                // A commit merged into a branch was never a revision of it.
                RefSpec::Commit(commit) => {
                    let branch = operation.session.branch();
                    observe_branch_commit(graph, execution, branch, commit)?
                }
                spec => operation.observe_ref(spec)?,
            };
            let tag = operation
                .branch_port()
                .frontier_tag(observed.lifecycle_incarnation())?;
            let branch = home_product_branch(observed.lifecycle_incarnation());
            // A tag's own commit only forks the one it was cut from.
            let (revision, commit_generation, disclosed) = match &tag {
                Some(tag) => (
                    tag.product_revision(),
                    observed.commit_generation().saturating_sub(1),
                    disclose_tagged(graph, execution, &observed)?,
                ),
                None => (
                    observed.reference_generation().get(),
                    observed.commit_generation(),
                    disclose_head(graph, execution, &observed)?,
                ),
            };
            Ok(ResolvedRef {
                branch,
                revision: ProductRevision(revision),
                commit_generation,
                disclosed,
                tag,
            })
        })
    }
}
