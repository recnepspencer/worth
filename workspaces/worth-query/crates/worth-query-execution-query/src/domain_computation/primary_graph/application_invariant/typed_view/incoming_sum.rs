//! A declared signed sum over incoming relations, read at the commit boundary.
//!
//! Native folds the sum with the incoming-relation aggregate's own state, so a
//! rule refuses exactly what an operation's `summarize_exclusive_incoming`
//! refuses: a source related twice, a value that is not a signed scalar, and a
//! total outside `i64`. The read visits the target's incoming relations and
//! each source's outgoing ones, and no other record.
use worth_foundational::facade::{AspectValue, ContractValidatedAspectValueView};
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::indexes::{
    IncomingRelationAggregateDenial as Native, IncomingRelationAggregateOp,
    IncomingRelationAggregateState,
};

use super::super::super::invariant_projection::WorthQueryInvariantAggregate;
use super::{
    denial, map_structural_error, WorthQueryApplicationInvariantEntity,
    WorthQueryApplicationInvariantReadView, WorthQueryInvariantAccessDenial,
    WorthQueryInvariantAccessDenialKind as Kind,
};
use crate::domain_computation::primary_graph::application_invariant::{
    WorthQueryApplicationInvariantFieldBinding as FieldBinding,
    WorthQueryApplicationInvariantIncomingSumBinding as SumBinding,
};

impl<Schema> WorthQueryApplicationInvariantReadView<'_, Schema> {
    /// The bound field summed over the sources each related to `target`, and to
    /// nothing else, through the bound relation, with how many contributed.
    ///
    /// Each read is of this view and within the rule's prepared scope: a rule
    /// prepares the sums it evaluates by reading them in `prepare_scope`.
    pub fn summarize_exclusive_incoming<Relation, From, To, Value>(
        &self,
        sum: &SumBinding<Schema, Relation, From, To, Value>,
        target: &WorthQueryApplicationInvariantEntity<Schema, To>,
    ) -> Result<WorthQueryInvariantAggregate<Value>, WorthQueryInvariantAccessDenial> {
        let relation = &sum.relation;
        self.check_binding(&relation.binding_identity)?;
        self.check_binding(&sum.field.binding_identity)?;
        self.relations
            .require_relation_kind(relation.relation_kind)
            .map_err(|error| map_structural_error(error, "relation kind"))?;
        self.check_entity(target, relation.to_kind)?;
        let mut total = IncomingRelationAggregateState::default();
        for id in self.adjacent(target.entity_id, false)? {
            let record = self
                .relations
                .relation(id)
                .map_err(|error| map_structural_error(error, "relation record"))?;
            self.reads.edge();
            if record.kind_id != relation.relation_kind {
                continue;
            }
            self.admission
                .relation(record.relation_id, self.relations.read_budget())?;
            if !self.related_only_by(record.source, id, relation.relation_kind)? {
                total.ambiguous = 1;
                continue;
            }
            match self.signed_value(record.source, &sum.field)? {
                Some(value) => total
                    .push_signed(value)
                    .ok_or_else(|| sum_denial(Native::SourceCountOverflow))?,
                None => total.invalid = 1,
            }
        }
        let aggregate = total
            .evaluate(IncomingRelationAggregateOp::SumI64)
            .map_err(sum_denial)?;
        let value = (sum.decode_sum)(aggregate.value)
            .map_err(|_| denial(Kind::InvalidValue, "incoming sum value"))?;
        Ok(WorthQueryInvariantAggregate::new(
            value,
            aggregate.source_count,
        ))
    }

    fn adjacent(
        &self,
        entity: EntityId,
        outgoing: bool,
    ) -> Result<Vec<RelationId>, WorthQueryInvariantAccessDenial> {
        let ids = if outgoing {
            self.relations.outgoing_relations_for_entity(entity)
        } else {
            self.relations.incoming_relations_for_entity(entity)
        }
        .map_err(|error| denial(Kind::WorkBudgetExceeded, format!("{error:?}")))?;
        self.reads.adjacency();
        Ok(ids)
    }

    /// Whether `relation` is the source's only relation of `kind`.
    fn related_only_by(
        &self,
        source: EntityId,
        relation: RelationId,
        kind: worth_relational::facade::identity::KindId,
    ) -> Result<bool, WorthQueryInvariantAccessDenial> {
        for other in self.adjacent(source, true)? {
            if other == relation {
                continue;
            }
            let record = self
                .relations
                .relation(other)
                .map_err(|error| map_structural_error(error, "source relation"))?;
            self.reads.edge();
            if record.kind_id == kind {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The source's stored signed value, or `None` where it holds none.
    fn signed_value<From, Value>(
        &self,
        source: EntityId,
        field: &FieldBinding<Schema, From, Value>,
    ) -> Result<Option<i64>, WorthQueryInvariantAccessDenial> {
        let kind = self
            .relations
            .entity_kind(source)
            .map_err(|error| map_structural_error(error, "incoming source"))?;
        self.reads.endpoint();
        if kind != field.entity_kind {
            return Err(denial(Kind::WrongEntityKind, "incoming source kind"));
        }
        self.admission
            .entity(source, self.relations.read_budget())?;
        let state = self
            .aspects
            .entity_aspect_state(source)
            .map_err(|error| map_structural_error(error, "incoming source aspect state"))?;
        self.reads.field();
        let aspect = state.get(field.locator.aspect().aspect_key());
        let key = field.locator.field_path().fields().first();
        Ok(match aspect.map(|value| value.view()) {
            Some(ContractValidatedAspectValueView::Struct(fields)) => {
                match key.and_then(|key| fields.get(key)) {
                    Some(AspectValue::Int64(value)) => Some(*value),
                    _ => None,
                }
            }
            _ => None,
        })
    }
}

/// The aggregate's own refusals, named by what the rule asked for.
fn sum_denial(cause: Native) -> WorthQueryInvariantAccessDenial {
    let subject = match cause {
        Native::AmbiguousSourceRelation => "a source related more than once",
        Native::ArithmeticOverflow => "incoming sum overflow",
        Native::SourceCountOverflow => "incoming source count overflow",
        Native::InvalidScalar => "incoming source without a signed value",
        Native::ProjectionWorkLimit => return denial(Kind::WorkBudgetExceeded, "incoming sum"),
        Native::Execution(cause) => return denial(Kind::Execution(cause), "incoming sum"),
        Native::SnapshotUnavailable | Native::IndexUnavailable => "incoming sum unavailable",
    };
    denial(Kind::InvalidValue, subject)
}
