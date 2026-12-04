//! A declared signed sum over incoming relations, read at the commit boundary.
//!
use worth_relational::facade::indexes::IncomingRelationAggregateDenial as Native;

use super::super::super::invariant_projection::WorthQueryInvariantAggregate;
use super::{
    denial, WorthQueryApplicationInvariantEntity, WorthQueryApplicationInvariantReadView,
    WorthQueryInvariantAccessDenial, WorthQueryInvariantAccessDenialKind as Kind,
};
use crate::domain_computation::primary_graph::application_invariant::WorthQueryApplicationInvariantIncomingSumBinding as SumBinding;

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
        self.check_entity(target, relation.to_kind)?;
        let (aggregate, computed_steps) = self.admission.incoming_sum(
            (relation.relation_kind, target.entity_id, self.posture),
            &sum.field.locator,
            self.relations.read_budget(),
            || {
                self.relations
                    .incoming_signed_sum(
                        relation.relation_kind,
                        relation.to_kind,
                        sum.field.entity_kind,
                        &sum.field.locator,
                        target.entity_id,
                    )
                    .map_err(sum_denial)
            },
        )?;
        if let Some(steps) = computed_steps {
            self.reads.aggregate_work(steps);
        } else {
            self.reads.reused_aggregate();
        }
        let value = (sum.decode_sum)(aggregate.value)
            .map_err(|_| denial(Kind::InvalidValue, "incoming sum value"))?;
        Ok(WorthQueryInvariantAggregate::new(
            value,
            aggregate.source_count,
        ))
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
