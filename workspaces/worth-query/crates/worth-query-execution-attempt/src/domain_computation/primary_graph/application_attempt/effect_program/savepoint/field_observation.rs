//! Observe an actual staged image using a field already admitted for decision reads.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::{
    fact::{WorthQueryApplicationFactKey, WorthQueryApplicationObservedFact},
    read_set::fact_observation::observe_applied_fact,
};
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_schema::fragment::ColumnIdentity;

impl<S, O, I, Scope> Builder<S, O, I, Scope> {
    pub(crate) fn observe_authoring_field<Entity>(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        target: &WorthQueryApplicationEffectEntity<S, Entity>,
        field: ColumnIdentity,
    ) -> Result<Option<AspectValue>, WorthQuerySavepointDenial> {
        if self.authoring.savepoints.transaction.is_none() {
            return Err(WorthQuerySavepointDenial::UnsupportedCandidate);
        }
        self.validate_target(target, field.entity())?;
        let locator = self.field_locator(field.entity(), field.aspect(), field.field())?;
        let read_denied = || {
            denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredDecisionRead,
                field.field(),
            )
        };
        let EntityReference::Existing(entity_id) = target.borrowed().reference else {
            return Err(read_denied().into());
        };
        let ordinal = self
            .read_set
            .core
            .effect_routes
            .field_ordinal(&self.read_set.core.facts, *entity_id, &locator)
            .ok_or_else(read_denied)?;
        if self
            .read_set
            .core
            .installed_read_scopes
            .get(ordinal)
            .is_none()
        {
            return Err(read_denied().into());
        }
        let key = WorthQueryApplicationFactKey::Field {
            entity: field.entity().to_owned(),
            entity_id: *entity_id,
            locator,
        };
        let layout = Arc::clone(&self.authoring.layout);
        let mut result = None;
        self.inspect_savepoint_body(execution, &mut |pin| {
            result = Some(observe_applied_fact(execution, &layout, &key, pin));
        })?;
        match result.expect("successful native validation lends its image")? {
            WorthQueryApplicationObservedFact::Field { value, .. } => Ok(Some(value)),
            WorthQueryApplicationObservedFact::AbsentField { .. }
            | WorthQueryApplicationObservedFact::OptionalAspectAbsent { .. } => Ok(None),
            _ => Err(read_denied().into()),
        }
    }
}
