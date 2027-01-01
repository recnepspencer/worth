//! The zero-write preview door, [`Session::preview`], and the staged
//! publication helper.

use worth_query_decl::lowering::{Action, Declares, Latest, ProgramScope, WorthAction};

use super::Session;
use crate::read::WorldRead;
use crate::write::{InstalledAction, Plan, Proposal, ProposedWorld, World};
use crate::Error;

impl<P: ProgramScope> Session<P> {
    /// Runs installed declared action `A` on the session's branch without
    /// committing: drafts, settles every derived output and law, lends
    /// `inspect` a read-only [`WorldRead`], and drops the candidate.
    #[inline]
    pub fn preview<A: InstalledAction<P> + WorthAction<Basis = Latest>, R>(
        &self,
        input: A,
        inspect: impl FnOnce(A::Made, &WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<R, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        let plan = Plan::installed::<P>(
            self.program().name(),
            self.current_branch()?,
            self.principal(),
            input,
            None,
        )?;
        self.preview_plan(&plan, None, inspect)
    }
    /// Inspect precisely the operation covered by a step-up proof without spending it.
    pub fn preview_plan<A: InstalledAction<P, Basis = Latest>, R>(
        &self,
        plan: &Plan<A>,
        proof: Option<&crate::FreshAuthProof>,
        inspect: impl FnOnce(A::Made, &WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<R, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        let branch = self.current_branch()?;
        let resources = self.resources_ref()?;
        let request = plan.resolve(self.program().name(), branch, self.reader(), proof)?;
        let target = (branch, self.inner.actor);
        crate::write::preview(&self.inner.core, resources, target, request, inspect)
    }

    /// Stages `run` for read-only inspection before publication. Consume the
    /// returned [`ProposedWorld`] with [`ProposedWorld::publish`] to publish
    /// without re-running settlement if neither head, authority, nor policy
    /// has moved.
    #[inline]
    pub fn prepare_preview<A: InstalledAction<P> + WorthAction<Basis = Latest>, R>(
        &self,
        plan: &Plan<A>,
        proof: Option<&crate::FreshAuthProof>,
        inspect: impl FnOnce(&A::Made, &WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<Proposal<P, A::Made, R>, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        let branch = self.current_branch()?;
        let resources = self.resources_ref()?;
        let target = (branch, self.inner.actor);
        crate::write::prepare_preview(
            &self.inner.core,
            resources,
            target,
            self.publication.clone(),
            plan.resolve(self.program().name(), branch, self.reader(), proof)?,
            inspect,
        )
    }

    /// Settle one installed action without publishing it. The result owns
    /// the exact settlement it exposes to readers.
    pub fn with<A: InstalledAction<P> + WorthAction<Basis = Latest>>(
        &self,
        action: A,
    ) -> Result<ProposedWorld<P, A::Made>, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        let (_, proposed) = self
            .prepare_preview(
                &Plan::installed::<P>(
                    self.program().name(),
                    self.current_branch()?,
                    self.principal(),
                    action,
                    None,
                )?,
                None,
                |_, _| Ok(()),
            )?
            .settled()?;
        Ok(proposed)
    }

    /// Read a commit in the current branch's history.
    pub fn at(&self, commit: worth_id::CommitId) -> Result<World<P>, Error> {
        self.pin_at(super::PinTarget::Commit(commit))
            .map(World::published)
    }

    /// Read a named branch's head without changing this session's branch.
    pub fn branch(&self, name: &str) -> Result<World<P>, Error> {
        let branch = self.branches().lookup(name)?;
        self.pin_at(super::PinTarget::Branch(branch))
            .map(World::published)
    }
}
