//! Child reads through an owned relation's native `(owner, key)` index.
use super::*;
use worth_query_declaration::facade::application_schema::fragment::{
    Fragment, OwnedRelation, Scalar,
};

impl<Schema, Binding> DecisionReader<'_, '_, '_, Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
{
    /// Read the child holding `key` under `owner`, in work logarithmic in the
    /// owner's children. The decision depends on that one point whether it
    /// was present or absent: a sibling key never makes it stale, and a child
    /// later taking an absent key always does.
    #[allow(clippy::type_complexity)]
    pub fn owned_child_by_key<Relation, Key>(
        &mut self,
        _: Relation,
        owner: &WorthQueryInvariantEntityIdentity<Schema, Relation::To>,
        key: &Key,
    ) -> Result<
        Option<WorthQueryInvariantEntityIdentity<Schema, Relation::Child>>,
        HandlerExecutionDenial,
    >
    where
        Relation: OwnedRelation<Schema> + OperationReads<Binding::Operation>,
        Key: 'static,
        <Relation::Fragment as Fragment>::Bindings: Scalar<Key>,
    {
        self.with_execution_request(HandlerExecutionDenial::new, |reader| {
            reader
                .reader
                .decision_owned_child_by_key::<Relation, Key>(owner, key)
        })
    }

    /// Read every child of `owner` in `(key, child identity)` order, the same
    /// across warm edits and a cold reopen. The decision depends on the whole
    /// membership and on each member's key.
    #[allow(clippy::type_complexity)]
    pub fn owned_children<Relation>(
        &mut self,
        _: Relation,
        owner: &WorthQueryInvariantEntityIdentity<Schema, Relation::To>,
    ) -> Result<
        Vec<WorthQueryInvariantEntityIdentity<Schema, Relation::Child>>,
        WorthQueryInvariantProjectionTraversalDenial,
    >
    where
        Relation: OwnedRelation<Schema> + OperationReads<Binding::Operation>,
    {
        self.with_execution_request(
            |cause| traversal_execution_denial(cause, Relation::NAME),
            |reader| reader.reader.decision_owned_children::<Relation>(owner),
        )
    }
}
