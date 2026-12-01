//! Persistent-name resolution whose answer stays at the predecessor's basis.
use super::*;
use worth_query_declaration::facade::application_naming::{
    NameSelection, ResolvedName, WorthQueryName, WorthQueryNamedKind,
};
use worth_query_execution_lineage::facade::primary_graph::{
    NameOwnerOf, WorthQueryDecisionNameDenial,
};
use worth_query_execution_naming::facade::ExecutionNameResolveDenial;

/// Resolution's own typed outcome at a predecessor's basis: the resolved
/// records, or a refusal whose candidates carry their owners, as
/// predecessor-qualified handles either way.
pub type BeforeNameResolution<S, E> = Result<
    ResolvedName<BeforeEntity<S, E>>,
    ExecutionNameResolveDenial<E, BeforeEntity<S, NameOwnerOf<E>>>,
>;

impl<S: ApplicationSchema, O> BeforeDecisionReader<'_, '_, '_, S, O> {
    /// Resolves a held entity name at this predecessor's basis under
    /// `selection`: what the name designated there, whatever it designates
    /// now. Resolved records are [`BeforeEntity`] handles, which no current
    /// read and no write accepts. The outer result is the read's admission
    /// under the observed operation's declared reads; the inner one is
    /// resolution's own typed outcome.
    ///
    /// Several live candidates under a selection that names one refuse
    /// `Ambiguous`, each with the owners its kind's declared owner chain
    /// reaches; resolution never picks one.
    ///
    /// The answer is descriptive: nothing it rests on is rechecked at the
    /// current basis. A refused admission or name read makes the whole
    /// observation refuse, even when its error is swallowed. A predecessor
    /// captured inside an edit envelope refuses a name that envelope's earlier
    /// members bore, ended or may restore, with the `*Candidate*` denials.
    ///
    /// Complexity: O(lineage path from `held` to its frontier) plus the owner
    /// chain of each matched record, all charged to this observation's work
    /// budget; never O(names) or O(commits).
    pub fn resolve<E>(
        &mut self,
        held: &WorthQueryName<E>,
        selection: &NameSelection,
    ) -> Result<BeforeNameResolution<S, E>, WorthQueryDecisionNameDenial>
    where
        E: ApplicationEntityMarkerIdentity<S> + OperationReads<O> + WorthQueryNamedKind,
    {
        Ok(self
            .reader
            .resolve(held, selection)?
            .map(|resolved| resolved.map(|identity| BeforeEntity { identity }))
            .map_err(|denial| denial.map_owners(|identity| BeforeEntity { identity })))
    }
}
