//! Connectivity of the induced graph over a caller's already disclosed projection.
use super::*;
use crate::execution::RelationalExecutionDenialCause as Cause;
use crate::facade::read::PinnedStructuralWalkBudget;
use crate::inspection::data::ConnectivityInspectionBudget;

#[derive(Clone, Copy, Debug)]
pub enum SelectedConnectivityRequest {
    Neighbors(EntityId),
    BreadthFirst(EntityId),
    /// Follow projected edge direction and require a complete walk within the bounds.
    BoundedRelationWalk {
        root: EntityId,
        limits: PinnedStructuralWalkBudget,
    },
    /// Return the reflexive transitive closure of the root as a set.
    DirectedClosure {
        root: EntityId,
        limits: PinnedStructuralWalkBudget,
    },
    Components,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SelectedConnectivity {
    Neighbors(Vec<EntityId>),
    BreadthFirst(Vec<EntityId>),
    DirectedClosure(BTreeSet<EntityId>),
    Components(Vec<Vec<EntityId>>),
}

#[derive(Debug)]
pub enum SelectedConnectivityDenial {
    Execution(Cause),
    Budget(InspectionDegradation),
    RootUnavailable,
}

impl crate::runtime::RelationalRuntime {
    /// Analyze an already selected vertex and edge projection. The native
    /// component kernel owns traversal and deterministic neighbor order.
    pub fn selected_connectivity(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        selection: SelectedConnectivityRequest,
        entities: impl Iterator<Item = EntityId> + Clone,
        edges: impl Iterator<Item = (EntityId, EntityId)> + Clone,
        budget: ConnectivityInspectionBudget,
    ) -> Result<SelectedConnectivity, SelectedConnectivityDenial> {
        use SelectedConnectivityDenial as Denial;
        crate::visibility::materialization::read_records::read_work::metered(
            execution,
            |context| {
                let (adjacency, mut work) = selected_adjacency(
                    entities.clone(),
                    edges.clone(),
                    &budget,
                    context,
                    matches!(
                        selection,
                        SelectedConnectivityRequest::BoundedRelationWalk { .. }
                            | SelectedConnectivityRequest::DirectedClosure { .. }
                    ),
                )?;
                match selection {
                    SelectedConnectivityRequest::Components => {
                        let entities = adjacency.keys().copied().collect::<Vec<_>>();
                        let (components, _) = components::connectivity_components(
                            &budget, true, &entities, &adjacency, work, context,
                        )
                        .map_err(Denial::Execution)?
                        .map_err(|(_, cause)| Denial::Budget(cause))?;
                        Ok(SelectedConnectivity::Components(
                            components
                                .into_iter()
                                .map(|component| {
                                    component.members.expect("requested component members")
                                })
                                .collect(),
                        ))
                    }
                    SelectedConnectivityRequest::Neighbors(root) => adjacency
                        .get(&root)
                        .map(|neighbors| {
                            SelectedConnectivity::Neighbors(neighbors.iter().copied().collect())
                        })
                        .ok_or(Denial::RootUnavailable),
                    SelectedConnectivityRequest::BreadthFirst(root)
                    | SelectedConnectivityRequest::BoundedRelationWalk { root, .. }
                    | SelectedConnectivityRequest::DirectedClosure { root, .. } => {
                        let limits = match selection {
                            SelectedConnectivityRequest::BoundedRelationWalk { limits, .. }
                            | SelectedConnectivityRequest::DirectedClosure { limits, .. } => {
                                Some(limits)
                            }
                            _ => None,
                        };
                        if !adjacency.contains_key(&root) {
                            return Err(Denial::RootUnavailable);
                        }
                        let mut seen = BTreeSet::from([root]);
                        let members = components::breadth_first(
                            root, &adjacency, &mut seen, &mut work, &budget, context, limits,
                        )
                        .map_err(Denial::Execution)?
                        .map_err(Denial::Budget)?;
                        Ok(match selection {
                            SelectedConnectivityRequest::DirectedClosure { .. } => {
                                SelectedConnectivity::DirectedClosure(seen)
                            }
                            _ => SelectedConnectivity::BreadthFirst(members),
                        })
                    }
                }
            },
            |_| 0,
        )
        .map_err(Denial::Execution)?
    }
}

fn selected_adjacency(
    entities: impl IntoIterator<Item = EntityId>,
    edges: impl IntoIterator<Item = (EntityId, EntityId)>,
    budget: &ConnectivityInspectionBudget,
    context: &mut worth_execution::MapKernelContext<'_, '_>,
    directed: bool,
) -> Result<(BTreeMap<EntityId, BTreeSet<EntityId>>, ConnectivityWork), SelectedConnectivityDenial>
{
    use SelectedConnectivityDenial as Denial;
    let mut work = ConnectivityWork::default();
    let mut adjacency = BTreeMap::<_, BTreeSet<_>>::new();
    let checkpoint = |context: &mut worth_execution::MapKernelContext<'_, '_>,
                      work: &ConnectivityWork| {
        context
            .checkpoint(1)
            .map_err(|stop| Denial::Execution(crate::execution::denial::kernel_stop(stop)))?;
        if work.work_units > budget.max_work_units {
            return Err(Denial::Budget(InspectionDegradation::WorkBudgetExceeded));
        }
        Ok(())
    };
    for entity in entities {
        work.record_entity_scan();
        checkpoint(context, &work)?;
        if work.entity_scans > budget.max_entities {
            return Err(Denial::Budget(InspectionDegradation::EntityBudgetExceeded));
        }
        adjacency.entry(entity).or_default();
    }
    for (source, target) in edges {
        work.record_relation_scan();
        checkpoint(context, &work)?;
        if work.relation_scans > budget.max_relations {
            return Err(Denial::Budget(
                InspectionDegradation::RelationBudgetExceeded,
            ));
        }
        if adjacency.contains_key(&source) && adjacency.contains_key(&target) {
            adjacency.get_mut(&source).unwrap().insert(target);
            if !directed {
                adjacency.get_mut(&target).unwrap().insert(source);
            }
        }
    }
    Ok((adjacency, work))
}
