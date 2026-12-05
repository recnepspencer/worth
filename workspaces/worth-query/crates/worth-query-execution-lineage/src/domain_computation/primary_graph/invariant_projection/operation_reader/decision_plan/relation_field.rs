//! Admit relation-payload reads through the installed operation relation scope.
use super::*;
use crate::domain_computation::primary_graph::{
    application_attempt::fact::{
        relation_field::RelationFieldRead, WorthQueryApplicationObservedRelation,
    },
    value_decode::ScalarFieldDecoder,
};
use worth_query_declaration::facade::application_schema::fragment::RelationSelection;

impl<S: ApplicationSchema, Operation>
    WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, S, Operation>
{
    pub fn decision_relation_field<R, From, To, Field>(
        &mut self,
        identity: &WorthQueryInvariantRelation<S, R, From, To>,
        field: Field,
    ) -> Result<Option<Field::Value>, WorthQueryInvariantDecisionPlanDenial>
    where
        R: OperationReads<Operation>,
        Field: RelationSelection<Entity = R, From = From, To = To>,
        Field::Binding: ApplicationReadableScalarValueBinding,
    {
        use WorthQueryInvariantDecisionPlanDenial as Denial;
        use WorthQueryInvariantDecisionPlanDenialKind as Kind;
        let target = ApplicationOperationDecisionReadTarget::Relation {
            relation: field.entity().to_owned(),
            from: field.from().to_owned(),
            to: field.to().to_owned(),
        };
        self.admit_decision_target(&target)?;
        let from = identity.from();
        let to = identity.to();
        settled_reads::admit_entity(self.source_query, field.from(), from.entity_id)?;
        settled_reads::admit_entity(self.source_query, field.to(), to.entity_id)?;
        if !self.reader.identity_is_local(from, field.from())
            || !self.reader.identity_is_local(to, field.to())
        {
            return Err(Denial::new(Kind::ForeignIdentity, field.entity()));
        }
        let locator = self
            .reader
            .layout
            .relation_field_locator(field.entity(), field.aspect(), field.field())
            .cloned()
            .ok_or_else(|| Denial::new(Kind::FieldNotInstalled, field.field()))?;
        let key = WorthQueryApplicationFactKey::RelationField(RelationFieldRead {
            relation: field.entity().to_owned(),
            edge: WorthQueryApplicationObservedRelation {
                relation_id: identity.relation_id(),
                from: from.entity_id,
                to: to.entity_id,
            },
            locator,
        });
        let mut decoded = ScalarFieldDecoder::<Field::Binding>::new();
        let observed = self.reader.native_read().relation_field(
            identity.relation_id(),
            from.native_identity(),
            to.native_identity(),
            field.identity(),
            (field.from(), field.to()),
            &mut decoded,
        );
        self.decision_facts.record(
            key,
            if observed.is_some() {
                DecisionReadOutcome::Observed
            } else {
                DecisionReadOutcome::Failed
            },
        );
        observed.ok_or_else(|| Denial::new(Kind::ForeignIdentity, field.field()))?;
        Ok(decoded.value)
    }
}
