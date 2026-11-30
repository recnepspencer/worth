//! Durable conflict resolution, from open session to submitted proposal.

use crate::{
    EndpointResolution, FieldResolution, InstallableProgram, InvariantResolution,
    LifecycleResolution, MergeDenial, MergeSessionId, NamingResolution, ProductRevision,
    ProposalId, Session, SetResolution, UnresolvedConflict,
};
use std::convert::Infallible;
use std::marker::PhantomData;

/// Conflicts remain.
pub struct Open;
/// Every conflict is resolved and the draft is sealed.
pub struct Resolved;

/// One merge's durable resolution state.
pub struct MergeSession<Schema, State> {
    issued: Infallible,
    state: PhantomData<(Schema, State)>,
}

/// A prepared merge awaiting approval.
pub struct MergeProposal<Schema> {
    issued: Infallible,
    schema: PhantomData<Schema>,
}

impl<Schema> MergeProposal<Schema> {
    pub fn id(&self) -> ProposalId {
        match self.issued {}
    }
}

/// What proposing produced. None of these moved the target.
pub enum ProposeOutcome<Schema> {
    AlreadyCurrent { revision: ProductRevision },
    Proposed(MergeProposal<Schema>),
    Conflicted(MergeSession<Schema, Open>),
}

impl<Schema, State> MergeSession<Schema, State> {
    pub fn id(&self) -> MergeSessionId {
        match self.issued {}
    }
}

impl<Schema: 'static> MergeSession<Schema, Open> {
    /// The next conflict, owned, so the session stays free to resolve it.
    pub fn next_unresolved<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        _agent: &Session<'_, P>,
    ) -> Result<Option<UnresolvedConflict<Schema>>, MergeDenial> {
        match self.issued {}
    }

    pub fn resolve_field<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        _agent: &Session<'_, P>,
        _resolution: FieldResolution<Schema>,
    ) -> Result<(), MergeDenial> {
        match self.issued {}
    }

    pub fn resolve_set<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        _agent: &Session<'_, P>,
        _resolution: SetResolution<Schema>,
    ) -> Result<(), MergeDenial> {
        match self.issued {}
    }

    pub fn resolve_naming<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        _agent: &Session<'_, P>,
        _resolution: NamingResolution<Schema>,
    ) -> Result<(), MergeDenial> {
        match self.issued {}
    }

    pub fn resolve_endpoint<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        _agent: &Session<'_, P>,
        _resolution: EndpointResolution<Schema>,
    ) -> Result<(), MergeDenial> {
        match self.issued {}
    }

    pub fn resolve_invariant<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        _agent: &Session<'_, P>,
        _resolution: InvariantResolution<Schema>,
    ) -> Result<(), MergeDenial> {
        match self.issued {}
    }

    pub fn resolve_lifecycle<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        _agent: &Session<'_, P>,
        _resolution: LifecycleResolution<Schema>,
    ) -> Result<(), MergeDenial> {
        match self.issued {}
    }

    /// Fix the resolved draft. Refuses while any conflict remains.
    pub fn seal<P: InstallableProgram<Schema = Schema>>(
        self,
        _agent: &Session<'_, P>,
    ) -> Result<MergeSession<Schema, Resolved>, MergeDenial> {
        match self.issued {}
    }
}

impl<Schema: 'static> MergeSession<Schema, Resolved> {
    pub fn submit_proposal<P: InstallableProgram<Schema = Schema>>(
        self,
        _agent: &Session<'_, P>,
    ) -> Result<MergeProposal<Schema>, MergeDenial> {
        match self.issued {}
    }
}
