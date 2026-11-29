//! Lower installed predicates only after Query admits their observable influence.
use super::{
    read_execution_denial, ReadPlan, WorthQueryApplicationReadExecutionDenial as Denial,
    WorthQueryApplicationReadExecutionDenialKind as Kind,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout;
use worth_foundational::facade::{AspectKey, AspectValue, FieldKey, ScalarAspectType};
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryObservableInfluence::RowPresence, ApplicationQueryPredicateExpected,
        ApplicationQueryRelatedPolarity, ApplicationQueryWhereFilterProgram, RelationDirection,
    },
    application_schema::ApplicationFieldPresence,
};
use worth_query_installation::facade::{
    WorthQueryInstalledRelatedPredicate, WorthQueryInstalledWhereFilter,
};
use worth_relational::facade::runtime::{
    QueryField, QueryFieldEquals, QueryRelatedPolarity, QueryRelatedPredicate, QueryRowPredicate,
    QueryWhereFilter, RelationalAdjacencyDirection,
};

pub(super) struct PredicateAdmission<'a, 'plan> {
    pub plan: &'a ReadPlan<'plan>,
    pub graph: &'a WorthQueryPrimaryGraphLayout,
}

impl<'a> PredicateAdmission<'a, '_> {
    pub fn root(&self) -> Result<QueryRowPredicate<'a>, Denial> {
        let contract = self.plan.contract;
        let equalities = if contract.root_paths().is_empty() {
            Vec::new()
        } else {
            contract
                .predicates()
                .iter()
                .map(|predicate| {
                    let field = predicate.field();
                    if field.0 != contract.root_entity() {
                        return Err(self.plan.predicate_unavailable_denial());
                    }
                    let admitted = self
                        .plan
                        .governance
                        .admit_internal_projection(field, predicate.field_key(), RowPresence)
                        .ok_or_else(|| unavailable(field.2))?;
                    let layout = self
                        .graph
                        .equality_field(field.0, field.1, field.2)
                        .ok_or_else(|| self.plan.predicate_unavailable_denial())?;
                    if !admitted.admits_locator(&layout.locator) {
                        return Err(unavailable(field.2));
                    }
                    Ok(QueryFieldEquals {
                        field: super::super::super::native_query::field(
                            predicate.aspect_key(),
                            predicate.field_key(),
                            predicate.scalar_family(),
                            true,
                        ),
                        expected: Some(self.expected(predicate.expected())?),
                    })
                })
                .collect::<Result<_, Denial>>()?
        };
        Ok(QueryRowPredicate {
            equalities,
            where_filter: self.filter(contract.where_filter())?,
            ..Default::default()
        })
    }

    pub fn related(
        &self,
        related: &'a WorthQueryInstalledRelatedPredicate,
    ) -> Result<QueryRelatedPredicate<'a>, Denial> {
        if !self.plan.governance.admit_internal_relation(
            (related.relation(), related.from(), related.to()),
            related.direction(),
            RowPresence,
        ) {
            return Err(unavailable(related.relation()));
        }
        let layout = self
            .graph
            .relation(related.relation())
            .filter(|layout| {
                self.graph.entity_kind(related.from()) == Some(layout.from)
                    && self.graph.entity_kind(related.to()) == Some(layout.to)
            })
            .ok_or_else(|| read_execution_denial(Kind::TraversalUnavailable, related.relation()))?;
        let target_kind = self
            .graph
            .entity_kind(related.target_entity())
            .ok_or_else(|| unavailable(related.target_entity()))?;
        let target = self.related_target(related)?;
        Ok(QueryRelatedPredicate {
            relation_kind: layout.kind,
            direction: match related.direction() {
                RelationDirection::Forward => RelationalAdjacencyDirection::Outgoing,
                RelationDirection::Reverse => RelationalAdjacencyDirection::Incoming,
            },
            polarity: match related.polarity() {
                ApplicationQueryRelatedPolarity::Exists => QueryRelatedPolarity::Exists,
                ApplicationQueryRelatedPolarity::Absent => QueryRelatedPolarity::NotExists,
            },
            target_kind,
            target,
            max_related: related.max_related(),
        })
    }

    pub(super) fn related_target(
        &self,
        related: &'a WorthQueryInstalledRelatedPredicate,
    ) -> Result<QueryRowPredicate<'a>, Denial> {
        let equalities = related
            .target_predicates()
            .iter()
            .filter(|predicate| !predicate.is_relation_field())
            .map(|predicate| {
                Ok(QueryFieldEquals {
                    field: self.admit_field(
                        predicate.field(),
                        predicate.aspect_key(),
                        predicate.field_key(),
                        predicate.scalar_family(),
                        predicate.presence(),
                    )?,
                    expected: Some(self.expected(predicate.expected())?),
                })
            })
            .collect::<Result<_, Denial>>()?;
        Ok(QueryRowPredicate {
            equalities,
            where_filter: self.filter(related.target_where_filter())?,
            ..Default::default()
        })
    }

    fn filter(
        &self,
        filter: Option<&'a WorthQueryInstalledWhereFilter>,
    ) -> Result<Option<QueryWhereFilter<'a>>, Denial> {
        let Some(filter) = filter else {
            return Ok(None);
        };
        let fields = filter
            .fields()
            .iter()
            .map(|field| {
                Ok((
                    field.operand(),
                    self.admit_field(
                        field.field(),
                        field.aspect_key(),
                        field.field_key(),
                        field.scalar_family(),
                        field.presence(),
                    )?,
                ))
            })
            .collect::<Result<_, Denial>>()?;
        let constants = filter
            .parameters()
            .iter()
            .map(|param| {
                Ok((
                    param.operand(),
                    self.parameter(param.parameter())?,
                    param.is_optional(),
                ))
            })
            .chain(
                filter
                    .literals()
                    .iter()
                    .map(|literal| Ok((literal.operand(), literal.value(), false))),
            )
            .collect::<Result<_, Denial>>()?;
        Ok(Some(QueryWhereFilter {
            program: filter.program().compiled(),
            schema: filter.program().schema(),
            profile: ApplicationQueryWhereFilterProgram::PROFILE,
            fields,
            constants,
        }))
    }

    fn admit_field(
        &self,
        field: (&str, &str, &str),
        aspect: &AspectKey,
        key: &FieldKey,
        family: ScalarAspectType,
        presence: ApplicationFieldPresence,
    ) -> Result<QueryField, Denial> {
        self.plan
            .governance
            .admit_internal_projection(field, key, RowPresence)
            .ok_or_else(|| unavailable(field.2))?;
        Ok(super::super::super::native_query::field(
            aspect,
            key,
            family,
            presence == ApplicationFieldPresence::Optional,
        ))
    }

    pub(super) fn expected(
        &self,
        expected: &'a ApplicationQueryPredicateExpected,
    ) -> Result<&'a AspectValue, Denial> {
        match expected {
            ApplicationQueryPredicateExpected::Parameter(name) => self.parameter(name),
            ApplicationQueryPredicateExpected::Value(value) => Ok(value),
        }
    }

    fn parameter(&self, name: &str) -> Result<&'a AspectValue, Denial> {
        let bindings = self.plan.parameters.bindings();
        bindings
            .binary_search_by(|(key, _)| key.as_ref().cmp(name))
            .map(|index| &bindings[index].1)
            .map_err(|_| unavailable(name))
    }
}

fn unavailable(subject: &str) -> Denial {
    read_execution_denial(Kind::ProjectionUnavailable, subject)
}
