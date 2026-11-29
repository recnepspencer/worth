//! Admit the target filter and ordering before Native selects relation occurrences.
use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_query_admission::facade::application_query::WorthQueryAdmittedApplicationQueryParameters;
use worth_query_declaration::facade::application_query::ApplicationQueryObservableInfluence;
use worth_query_installation::facade::WorthQueryInstalledGraphRelation;
use worth_relational::facade::{
    identity::EntityId,
    runtime::{QueryCollectionScope, QueryFieldEquals, QueryRowPredicate, RelationalQueryPlan},
};

use super::{
    projection_denial, AdmittedOrdering, ResultTreeRead, ResultTreeWork,
    WorthQueryApplicationReadExecutionDenial,
};
use crate::domain_computation::primary_graph::{
    application_query::{
        disclosure::WorthQueryApplicationQueryGovernance, read_execution::native_query,
    },
    WorthQueryPrimaryGraphLayout,
};

#[allow(clippy::too_many_arguments)]
pub fn select_targets<T: Copy>(
    execution: &ExecutionRequest<'_, '_>,
    read: &ResultTreeRead<'_>,
    graph: &WorthQueryPrimaryGraphLayout,
    governance: &WorthQueryApplicationQueryGovernance,
    parameters: &WorthQueryAdmittedApplicationQueryParameters,
    relation: &WorthQueryInstalledGraphRelation,
    ordering: Option<&AdmittedOrdering<'_>>,
    targets: &mut Vec<T>,
    entity: impl Fn(&T) -> EntityId,
    work: &mut ResultTreeWork,
) -> Result<(), WorthQueryApplicationReadExecutionDenial> {
    let ordering = ordering.filter(|ordering| targets.len() > 1 && !ordering.terms().is_empty());
    let has_predicate = relation.predicate().is_some();
    if !has_predicate && ordering.is_none() {
        return Ok(());
    }
    let kind = graph
        .entity_kind(relation.child_entity())
        .ok_or_else(|| projection_denial(relation.child_entity()))?;
    let row = admit_target(graph, governance, parameters, relation, kind)?;
    let subject = relation.result_path();
    let bytes_per_target = size_of::<EntityId>() + ordering.map_or(0, |_| size_of::<T>());
    let bytes = targets.len().checked_mul(bytes_per_target).ok_or_else(|| {
        super::super::relational_read_denial(
            worth_relational::facade::transactions::RelationalExecutionDenialCause::ChargedBytesOverflow,
            subject,
        )
    })?;
    let _scratch = execution
        .reserve_retained_memory(bytes as u64)
        .map_err(|cause| super::super::relational_read_denial(cause.into(), subject))?;
    let mut candidates = super::allocate_result_vector(targets.len(), subject)?;
    candidates.extend(targets.iter().map(entity));
    let result = native_query::execute(
        subject,
        |admit_work| {
            read.execute_collection(
                execution,
                RelationalQueryPlan {
                    scope: QueryCollectionScope {
                        candidates: &candidates,
                        kind,
                        predicate: row,
                        related: &[],
                        relation_fields: &[],
                    },
                    ordering: ordering.map(AdmittedOrdering::collection_ordering),
                    window: None,
                    admit_work: Some(admit_work),
                },
            )
        },
        |units| {
            if has_predicate {
                work.charge_relation_predicate(units, subject)
            } else {
                work.charge_traversal_work(units as u64, subject)
            }
        },
    )?;
    super::read_witnesses::capture_plan(&result.witness, subject, work)?;
    work.reads.record_fields(result.field_reads);
    work.ordering_comparisons = work
        .ordering_comparisons
        .saturating_add(result.ordering_comparisons);
    if ordering.is_some() {
        let mut selected = super::allocate_result_vector(result.rows().len(), subject)?;
        for position in result.positions() {
            work.charge_traversal_work(1, subject)?;
            selected.push(targets[position]);
        }
        *targets = selected;
        return Ok(());
    }
    let mut selected = result.positions().peekable();
    let mut position = 0;
    targets.retain(|_| {
        let keep = selected.next_if_eq(&position).is_some();
        position += 1;
        keep
    });
    Ok(())
}

pub(super) fn admit_target<'a>(
    graph: &WorthQueryPrimaryGraphLayout,
    governance: &WorthQueryApplicationQueryGovernance,
    parameters: &'a WorthQueryAdmittedApplicationQueryParameters,
    relation: &WorthQueryInstalledGraphRelation,
    kind: worth_relational::facade::identity::KindId,
) -> Result<QueryRowPredicate<'a>, WorthQueryApplicationReadExecutionDenial> {
    let Some(predicate) = relation.predicate() else {
        return Ok(QueryRowPredicate::default());
    };
    let expected = predicate
        .parameter()
        .map(|parameter| {
            let bindings = parameters.bindings();
            bindings
                .binary_search_by(|(key, _)| key.as_ref().cmp(parameter))
                .ok()
                .map(|index| &bindings[index].1)
                .filter(|value| value.value_family() == predicate.scalar_family())
                .ok_or_else(|| projection_denial(parameter))
        })
        .transpose()?;
    let mut row = QueryRowPredicate::default();
    if let Some(field) = predicate.field() {
        let (aspect, key) = predicate
            .field_keys()
            .ok_or_else(|| projection_denial(relation.result_path()))?;
        let admitted = governance
            .admit_internal_projection(field, key, ApplicationQueryObservableInfluence::RowPresence)
            .ok_or_else(|| projection_denial(field.2))?;
        graph
            .equality_field(field.0, field.1, field.2)
            .filter(|layout| layout.entity_kind == kind && admitted.admits_locator(&layout.locator))
            .ok_or_else(|| projection_denial(field.2))?;
        row.equalities.push(QueryFieldEquals {
            field: native_query::field(aspect, key, predicate.scalar_family(), true),
            expected,
        });
    } else {
        let Some(AspectValue::EntityRef(expected)) = expected else {
            return Err(projection_denial(relation.result_path()));
        };
        row.identity = Some(*expected);
    }
    Ok(row)
}
