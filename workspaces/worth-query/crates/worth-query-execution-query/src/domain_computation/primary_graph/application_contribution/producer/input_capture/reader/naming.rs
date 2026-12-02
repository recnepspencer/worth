//! Persistent-name resolution is the wrapped decision reader's tracked read.
//!
//! What an answer rests on (each live resolved record and owner hop, and any
//! name history) is keyed as a decision fact of this capture, so splitting,
//! retiring or re-owning the named record stales the producer's captured
//! inputs. A refused read stays with the loan even if the owner catches it.
use super::*;
use worth_query_declaration::facade::application_naming::{
    NameSelection, WorthQueryName, WorthQueryNamedKind,
};
use worth_query_execution_lineage::facade::primary_graph::{
    NameOwnerOf, WorthQueryDecisionNameResolution,
};

impl<S, B, C> WorthQueryProducerInputReader<'_, '_, '_, S, B, C>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
    C: WorthQueryProducerInputCaptureDefinition<S>,
{
    /// Resolves a held entity name at this capture's basis under `selection`.
    /// The outer result is the read's admission under the producer
    /// operation's declared reads; the inner one is resolution's own typed
    /// outcome, whose resolved records are identities this capture can read
    /// further.
    ///
    /// Complexity: O(lineage path from `held` to its frontier) plus the owner
    /// chain of each matched record, all charged to the operation's projection
    /// work budget.
    pub fn resolve<E>(
        &mut self,
        held: &WorthQueryName<E>,
        selection: &NameSelection,
    ) -> Result<WorthQueryDecisionNameResolution<S, E>, HandlerExecutionDenial>
    where
        E: ApplicationEntityMarkerIdentity<S> + OperationReads<B::Operation> + WorthQueryNamedKind,
    {
        let result = self.reader.resolve(held, selection);
        self.checked(result)
    }

    /// Resolves a held entity name among the live records `owner` holds; an
    /// owner holding none refuses `NoCandidateInOwner` and never falls back to
    /// another owner. The operation must declare a read of each relation on
    /// the kind's owner chain.
    pub fn resolve_in<E>(
        &mut self,
        owner: &WorthQueryInvariantEntityIdentity<S, NameOwnerOf<E>>,
        held: &WorthQueryName<E>,
        selection: &NameSelection,
    ) -> Result<WorthQueryDecisionNameResolution<S, E>, HandlerExecutionDenial>
    where
        E: ApplicationEntityMarkerIdentity<S> + OperationReads<B::Operation> + WorthQueryNamedKind,
    {
        let result = self.reader.resolve_in(owner, held, selection);
        self.checked(result)
    }
}
