use super::{
    allocate_result_vector, projection_denial, AdmittedOrdering, ResultTreeRead, ResultTreeWork,
    WorthQueryApplicationProjectionNode, WorthQueryApplicationReadExecutionDenial,
};
use crate::domain_computation::primary_graph::application_query::projection::WorthQueryApplicationProjectedRelation;
use worth_query_installation::facade::WorthQueryInstalledGraphRelation;

#[allow(clippy::too_many_arguments)]
pub fn distribute_relation_rows(
    parents: &mut [WorthQueryApplicationProjectionNode],
    relation: &WorthQueryInstalledGraphRelation,
    counts: Vec<usize>,
    children: Vec<WorthQueryApplicationProjectionNode>,
    ordering: Option<(
        &AdmittedOrdering<'_>,
        &ResultTreeRead<'_>,
        &worth_execution::ExecutionRequest<'_, '_>,
    )>,
    work: &mut ResultTreeWork,

    predicate_counts: Vec<usize>,
    predicate_sources: Vec<worth_relational::facade::identity::EntityId>,
) -> Result<(), WorthQueryApplicationReadExecutionDenial> {
    let mut children = children.into_iter();
    let mut predicate_sources = predicate_sources.into_iter();
    for ((parent, count), predicate_count) in parents.iter_mut().zip(counts).zip(predicate_counts) {
        work.checkpoint(relation.result_path())?;
        work.material_slots::<WorthQueryApplicationProjectionNode>(count)?;
        work.material_slots::<worth_relational::facade::identity::EntityId>(predicate_count)?;
        work.material_text(relation.slot_type())?;
        let mut rows = allocate_result_vector::<WorthQueryApplicationProjectionNode>(
            count,
            relation.result_path(),
        )?;
        rows.extend(children.by_ref().take(count));
        let mut relation_predicate_sources =
            allocate_result_vector(predicate_count, relation.result_path())?;
        relation_predicate_sources.extend(predicate_sources.by_ref().take(predicate_count));
        if let Some((ordering, read, execution)) = ordering {
            ordering.order_rows(execution, read, &mut rows, work)?;
        }
        if rows.len() != count
            || relation_predicate_sources.len() != predicate_count
            || !parent.insert_relation(WorthQueryApplicationProjectedRelation::new(
                relation,
                relation_predicate_sources,
                rows,
            ))
        {
            return Err(projection_denial(relation.result_path()));
        }
    }
    if children.next().is_some() {
        return Err(projection_denial(relation.result_path()));
    }
    if predicate_sources.next().is_some() {
        return Err(projection_denial(relation.result_path()));
    }
    drop(children);

    Ok(())
}
