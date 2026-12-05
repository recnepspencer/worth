//! Select an ordinary invariant's index scope from its own proposal.
use super::super::{
    WorthQueryApplicationInvariantEntity, WorthQueryInvariantAccessDenial as Access,
    WorthQueryInvariantAccessDenialKind as Kind,
};
use super::{
    map_structural_error, ApplicationManagedIndexBinding, ApplicationSchema,
    WorthQueryApplicationInvariantManagedIndexBinding, WorthQueryApplicationInvariantScopePlanner,
    WorthQueryManagedIndexInvariantDenial as Denial, WorthQueryPreparedInvariantManagedIndex,
};

impl<S: ApplicationSchema> WorthQueryApplicationInvariantScopePlanner<'_, '_, S> {
    /// Retain a declared index for one scope observed during ordinary preparation.
    /// The returned token can be reborrowed from either view of this proposal.
    pub fn retain_managed_index_at<I: ApplicationManagedIndexBinding<S>, Scope>(
        &self,
        binding: &WorthQueryApplicationInvariantManagedIndexBinding<S, I>,
        scope: &WorthQueryApplicationInvariantEntity<S, Scope>,
    ) -> Result<WorthQueryPreparedInvariantManagedIndex<S, I>, Denial> {
        let subject = "managed index scope";
        if self.binding_identity != scope.binding_identity {
            return Err(Denial::Access(Access::new(Kind::ForeignBinding, subject)));
        }
        let affinity = self.lower.proposal_affinity();
        if affinity.is_none() || scope.proposal_affinity != affinity {
            return Err(Denial::Access(Access::new(Kind::ForeignView, subject)));
        }
        let relations = self.lower.relations();
        relations
            .require_entity_kind(scope.kind)
            .map_err(|error| Denial::Access(map_structural_error(error, subject)))?;
        if scope.kind != binding.program.scope_kind() {
            return Err(Denial::Access(Access::new(Kind::WrongEntityKind, subject)));
        }
        self.admission
            .require_entity(scope.entity_id, relations.read_budget())
            .map_err(Denial::Access)?;
        self.retain_index(binding, Some(scope.entity_id))
            .map_err(Into::into)
    }
}
