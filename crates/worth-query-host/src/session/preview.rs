//! Settle an action, a batch, or a plan for inspection and optional publication.

use worth_query_decl::lowering::{Action, Declares, Latest, ProgramScope};

use super::Session;
use crate::write::{InstalledAction, Plan, Proposal, ProposedWorld, World};
use crate::Error;

impl<P: ProgramScope> Session<P> {
    /// Settle one installed action or an atomic batch without publishing.
    pub fn with<K, I: Stage<P, K>>(&self, input: I) -> Result<I::Output, I::Refusal> {
        input.stage(self)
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

/// Inputs whose writes can be inspected together on a private settlement.
// v2-guard: law-trait
pub trait Stage<P: ProgramScope, K> {
    type Output;
    type Refusal: From<Error>;
    fn stage(self, session: &Session<P>) -> Result<Self::Output, Self::Refusal>;
}
impl<P: ProgramScope, A: InstalledAction<P, Basis = Latest>> Stage<P, Latest> for A
where
    P: Declares<Action, A>,
{
    type Output = ProposedWorld<P, A::Made>;
    type Refusal = A::Refusal;
    fn stage(self, s: &Session<P>) -> Result<ProposedWorld<P, A::Made>, A::Refusal> {
        let plan = s.plan(self).map_err(Error::from)?;
        let (_, world) = s.with((&plan, None))?.settled()?;
        Ok(world)
    }
}
impl<P: ProgramScope> Stage<P, crate::Batch<P>> for crate::Batch<P> {
    type Output = ProposedWorld<P, Vec<worth_id::EntityId>>;
    type Refusal = Error;
    fn stage(self, s: &Session<P>) -> Result<Self::Output, Error> {
        let target = (s.current_branch()?, s.reader());
        let core = &s.inner.core;
        let (_, world) = crate::write::stage(core, target, s.publication.clone(), |staging| {
            self.execute(
                core,
                s.resources_ref()?,
                target,
                s.principal(),
                Some(staging),
            )
        })?
        .settled()?;
        Ok(world)
    }
}

impl<P: ProgramScope, A: InstalledAction<P, Basis = Latest>> Stage<P, Plan<A>>
    for (&Plan<A>, Option<&crate::FreshAuthProof>)
where
    P: Declares<Action, A>,
{
    type Output = Proposal<P, A::Made, ()>;
    type Refusal = A::Refusal;
    fn stage(self, s: &Session<P>) -> Result<Self::Output, Self::Refusal> {
        let (plan, proof) = self;
        let branch = s.current_branch()?;
        crate::write::stage_action(
            &s.inner.core,
            s.resources_ref()?,
            (branch, s.inner.actor),
            s.publication.clone(),
            plan.resolve(s.program().name(), branch, s.reader(), proof)?,
        )
    }
}
