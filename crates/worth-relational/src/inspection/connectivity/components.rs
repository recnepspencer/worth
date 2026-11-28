use super::*;
pub(super) fn connectivity_components(
    budget: &crate::inspection::data::ConnectivityInspectionBudget,
    include_members: bool,
    entities: &[EntityId],
    adjacency: &BTreeMap<EntityId, BTreeSet<EntityId>>,
    mut work: ConnectivityWork,
    context: &mut worth_execution::MapKernelContext<'_, '_>,
) -> Result<
    Result<
        (Vec<ConnectivityComponentSummary>, ConnectivityWork),
        (ConnectivityWork, InspectionDegradation),
    >,
    crate::execution::RelationalExecutionDenialCause,
> {
    let mut visited = BTreeSet::new();
    let mut components = Vec::new();
    for entity in entities {
        if !visited.insert(*entity) {
            continue;
        }
        context
            .checkpoint(1)
            .map_err(crate::execution::denial::kernel_stop)?;
        work.record_component();
        if work.work_units > budget.max_work_units {
            return Ok(Err((work, InspectionDegradation::WorkBudgetExceeded)));
        }
        if work.components_evaluated > budget.max_components {
            return Ok(Err((work, InspectionDegradation::ComponentBudgetExceeded)));
        }
        let mut members =
            match breadth_first(*entity, adjacency, &mut visited, &mut work, budget, context)? {
                Ok(members) => members,
                Err(degradation) => return Ok(Err((work, degradation))),
            };
        members.sort();
        components.push(ConnectivityComponentSummary {
            member_count: members.len() as u64,
            members: include_members.then_some(members),
        });
    }
    Ok(Ok((components, work)))
}

pub(super) fn breadth_first(
    root: EntityId,
    adjacency: &BTreeMap<EntityId, BTreeSet<EntityId>>,
    visited: &mut BTreeSet<EntityId>,
    work: &mut ConnectivityWork,
    budget: &crate::inspection::data::ConnectivityInspectionBudget,
    context: &mut worth_execution::MapKernelContext<'_, '_>,
) -> Result<
    Result<Vec<EntityId>, InspectionDegradation>,
    crate::execution::RelationalExecutionDenialCause,
> {
    let mut queue = VecDeque::from([root]);
    let mut members = vec![root];
    while let Some(current) = queue.pop_front() {
        context
            .checkpoint(1)
            .map_err(crate::execution::denial::kernel_stop)?;
        work.record_frontier_expansion();
        if work.work_units > budget.max_work_units {
            return Ok(Err(InspectionDegradation::WorkBudgetExceeded));
        }
        if queue.len() as u64 > budget.max_frontier {
            return Ok(Err(InspectionDegradation::FrontierBudgetExceeded));
        }
        for neighbor in adjacency.get(&current).into_iter().flatten() {
            if visited.insert(*neighbor) {
                members.push(*neighbor);
                queue.push_back(*neighbor);
            }
        }
    }
    Ok(Ok(members))
}
