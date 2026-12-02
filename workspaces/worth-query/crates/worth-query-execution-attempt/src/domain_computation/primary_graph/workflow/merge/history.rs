//! What changed of a workflow from one commit to another.
use worth_relational::facade::identity::EntityId;

use super::instance::WorkflowInstances;
use super::scope::WorkflowScope;
use super::view::WorkflowView;
use super::WorkflowMergeDenial as Denial;
use crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WorkflowHistoryChange {
    /// The instance is only in the later commit.
    Enrolled,
    /// The instance ran, and still runs.
    Progressed,
    /// The instance ended.
    Ended,
    /// The instance is only in the earlier commit.
    Withdrawn,
    /// The lineage's definitions changed.
    Redefined,
}

/// Every instance and lineage of a scope that is not the same in both commits.
pub fn scope_changes(
    layout: &WorthQueryWorkflowLayout,
    scope: &WorkflowScope,
    (from, to): (&WorkflowView<'_>, &WorkflowView<'_>),
) -> Result<Vec<(EntityId, WorkflowHistoryChange)>, Denial> {
    let mut changes = Vec::new();
    for lineage in &scope.lineages {
        if definitions(layout, from, *lineage)? != definitions(layout, to, *lineage)? {
            changes.push((*lineage, WorkflowHistoryChange::Redefined));
        }
    }
    for instance in &scope.instances {
        if let Some(change) = instance_change(layout, *instance, (from, to))? {
            changes.push((*instance, change));
        }
    }
    Ok(changes)
}

fn instance_change(
    layout: &WorthQueryWorkflowLayout,
    instance: EntityId,
    (from, to): (&WorkflowView<'_>, &WorkflowView<'_>),
) -> Result<Option<WorkflowHistoryChange>, Denial> {
    let [from, to] = [from, to].map(|view| WorkflowInstances { layout, view });
    let sides = (from.history(instance)?, to.history(instance)?);
    Ok(match sides {
        (None, None) => None,
        (None, Some(_)) => Some(WorkflowHistoryChange::Enrolled),
        (Some(_), None) => Some(WorkflowHistoryChange::Withdrawn),
        (Some(before), Some(after)) if before == after => None,
        (Some(_), Some(_)) => Some(match from.live(instance)? && !to.live(instance)? {
            true => WorkflowHistoryChange::Ended,
            false => WorkflowHistoryChange::Progressed,
        }),
    })
}

/// What a lineage publishes: which definition is current, and each definition.
pub(super) fn definitions(
    layout: &WorthQueryWorkflowLayout,
    view: &WorkflowView<'_>,
    lineage: EntityId,
) -> Result<LineageDefinitions, Denial> {
    use worth_relational::facade::runtime::RelationalAdjacencyDirection as Direction;
    let read = |kind| view.edges(lineage, kind, Direction::Outgoing);
    let mut published = Vec::new();
    for edge in read(layout.lineage_definition_relation)? {
        published.push((edge, view.entity(edge.other)?));
    }
    Ok(LineageDefinitions {
        lineage: view.entity(lineage)?,
        current: read(layout.current_definition_relation)?,
        published,
    })
}

type HeldEntity = Option<(
    worth_relational::facade::identity::KindId,
    super::view::WorkflowFields,
)>;

#[derive(Debug, Eq, PartialEq)]
pub(super) struct LineageDefinitions {
    lineage: HeldEntity,
    current: Vec<super::view::WorkflowEdge>,
    published: Vec<(super::view::WorkflowEdge, HeldEntity)>,
}
