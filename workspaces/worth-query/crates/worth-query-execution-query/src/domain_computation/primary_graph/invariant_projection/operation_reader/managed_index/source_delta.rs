//! Issue typed identities for the exact before and after Source delta.
use super::*;

type SourceDelta<S, B> = (Vec<IndexEntity<S, B>>, Vec<IndexEntity<S, B>>);

pub(crate) fn observed_source_delta<S, Operation, B>(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, S, Operation>,
    source_query: Option<&SourceQueryReaderAccess<'_, S>>,
    intent: B::Input,
) -> Result<SourceDelta<S, B>, HandlerExecutionDenial>
where
    S: ApplicationSchema,
    B: ApplicationQueryBinding<S>,
    B::Input: ApplicationManagedIndexQueryIntent<S, Binding = B>,
    B::ScopeBinding: ApplicationQueryScopeResolution<S, B::PrincipalIdentity>,
    Value<S, B>: application_query::WorthQueryApplicationProjection<S, B::Query>,
{
    let entity = <Index<S, B> as ApplicationManagedIndexBinding<S>>::Entity::IDENTIFIER;
    let index = <Index<S, B> as ApplicationManagedIndexBinding<S>>::NAME;
    let delta = decision_index_read::<S, Operation, B, _>(
        reader,
        source_query,
        |execution, access, context, admit_scope, native, applied| {
            application_query::managed_index::read_decision::<S, B>(
                execution,
                access,
                intent,
                context,
                admit_scope,
                native,
                applied,
                Some(DecisionEntityRoot {
                    index,
                    entity,
                    source_delta: true,
                }),
            )
        },
    );
    let result = (|| {
        let DecisionRows::SourceDelta(changes) = delta? else {
            return Err(Failure::ForeignProjection);
        };
        let mut native = reader.reader_mut().native_read();
        let kind = native
            .layout
            .entity_kind(entity)
            .ok_or(Failure::ForeignProjection)?;
        let entity: Arc<str> = Arc::from(entity);
        let mut entities = |before| {
            changes
                .side(before)
                .iter()
                .map(|&id| native.managed_index_entity(id, &entity, kind, before))
                .collect()
        };
        Ok((entities(true), entities(false)))
    })();
    if result.is_err() {
        reader.decision_facts_mut().fail_managed_source();
    }
    result.map_err(Failure::into_handler)
}
