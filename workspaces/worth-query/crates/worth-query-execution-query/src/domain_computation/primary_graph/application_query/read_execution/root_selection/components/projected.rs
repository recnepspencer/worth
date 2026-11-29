//! Complete finite-member cohorts with carrier rows and original native support.
use super::*;
use crate::domain_computation::primary_graph::component_selection::storage;
use std::collections::BTreeSet;
use worth_relational::facade::schema::{
    NativeMemberDomain, NativeMemberKey, ProjectedMemberDomainParts,
};

type Denial = WorthQueryApplicationReadExecutionDenial;
type Body = AggregateObservation<NativeMemberKey>;

pub(super) struct ProjectedCensus {
    body: Arc<ComponentSelection>,
    rows: Vec<EntityId>,
}

pub(super) fn acquire(
    reader: &mut QueryComponentAcquisition<'_, '_, '_, '_, '_>,
    meaning: &ApplicationQueryComponentMeaning,
    context: &mut worth_execution::MapKernelContext<'_, '_>,
) -> Result<ProjectedCensus, Denial> {
    let NativeMemberDomain::Projected { projected } = &reader.layout.member_domain else {
        return Err(reader.outside_scope());
    };
    if meaning.selection() != ApplicationQueryComponentSelection::Census {
        return Err(reader.outside_scope());
    }
    let domain = reader
        .basis
        .runtime
        .schema()
        .projected_member_domain(projected)
        .ok_or_else(|| reader.outside_scope())?;
    let selected = reader.paths(reader.plan.root, RootPathOrientation::ForwardCensus, true)?;
    let visible = selected.roots;
    let total = visible
        .len()
        .checked_mul(domain.parts().cases.len())
        .ok_or_else(|| reader.native_denial(Cause::ChargedBytesOverflow))?;
    if total > reader.plan.maximum_result_count {
        return Err(read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::ResultLimitExceeded,
            reader.plan.name,
        ));
    }
    let execution = reader.basis.execution;
    let capacity = total
        .checked_add(1)
        .ok_or_else(|| reader.native_denial(Cause::ChargedBytesOverflow))?;
    let mut facts = storage::vector(execution, &reader.allocation, capacity)
        .map_err(|cause| reader.native_denial(cause))?;
    facts.push(selected.set_source.ok_or_else(|| reader.outside_scope())?);
    let mut bodies = storage::vector(execution, &reader.allocation, total)
        .map_err(|cause| reader.native_denial(cause))?;
    let mut seen = BTreeSet::new();
    for carrier in visible.keys().copied() {
        for (ordinal, case) in domain.parts().cases.iter().enumerate() {
            reader.work.checkpoint(reader.plan.name)?;
            if seen.contains(&(carrier, ordinal)) {
                continue;
            }
            let body = read(reader, domain.parts(), carrier, case)?;
            let mut contains_anchor = false;
            for member in body.native().members() {
                reader.work.checkpoint(reader.plan.name)?;
                let NativeMemberKey::Projected(member) = member else {
                    return Err(reader.outside_scope());
                };
                if member.domain != domain.parts().identity
                    || !visible.contains_key(&member.carrier)
                {
                    return Err(reader.outside_scope());
                }
                let ordinal = domain
                    .parts()
                    .cases
                    .binary_search(&member.case)
                    .map_err(|_| reader.outside_scope())?;
                reader
                    .allocation
                    .claim_tree::<(EntityId, usize)>(execution, seen.len())
                    .map_err(|cause| reader.native_denial(cause))?;
                if !seen.insert((member.carrier, ordinal)) {
                    return Err(reader.outside_scope());
                }
                contains_anchor |=
                    member.carrier == carrier && member.case.as_str() == case.as_str();
            }
            if !contains_anchor {
                return Err(reader.outside_scope());
            }
            facts.push(
                acquisition::observe_coupling(execution, &reader.allocation, &body, context)
                    .map_err(|cause| match cause {
                        SourceFactReadDenial::Execution(cause) => reader.native_denial(cause),
                        _ => reader.outside_scope(),
                    })?,
            );
            bodies.push(body);
        }
    }
    if total != seen.len() {
        return Err(reader.outside_scope());
    }
    bodies.sort_unstable_by_key(|body| body.native().identity());
    let mut rows = storage::vector(execution, &reader.allocation, total)
        .map_err(|cause| reader.native_denial(cause))?;
    for member in bodies.iter().flat_map(|body| body.native().members()) {
        reader.work.checkpoint(reader.plan.name)?;
        rows.push(member.carrier());
    }
    storage::body(execution, &reader.allocation).map_err(|cause| reader.native_denial(cause))?;
    let result = ComponentSelection::from_projected_query(
        reader.plan.contract,
        reader.plan.binding,
        reader.basis.graph,
        reader.plan.root,
        reader.plan.snapshot.clone(),
        bodies,
        facts,
        Arc::clone(&reader.allocation),
        || {
            AggregateObservation::checkpoint(context)?;
            reader.interruption.checkpoint()
        },
    )
    .map_err(|cause| reader.native_denial(cause))?
    .ok_or_else(|| reader.outside_scope())?;
    Ok(ProjectedCensus {
        body: Arc::new(result),
        rows,
    })
}

fn read(
    reader: &mut QueryComponentAcquisition<'_, '_, '_, '_, '_>,
    domain: &ProjectedMemberDomainParts,
    carrier: EntityId,
    case: &str,
) -> Result<Arc<Body>, Denial> {
    let subject = reader.plan.name;
    let execution = reader.basis.execution;
    let bytes = NativeMemberKey::projected_storage_bytes(&domain.identity, case)
        .ok_or_else(|| reader.native_denial(Cause::ChargedBytesOverflow))?;
    reader
        .allocation
        .claim(execution, bytes)
        .map_err(|cause| reader.native_denial(cause))?;
    storage::aggregate::<NativeMemberKey>(execution, &reader.allocation, subject)
        .map_err(|cause| reader.native_denial(cause))?;
    let key = NativeMemberKey::projected_key(&domain.identity, carrier, case);
    super::super::super::entry_observation::record_component_native_acquisition();
    let control = || reader.interruption.checkpoint();
    let selected = Body::read_member_projected(
        reader.basis.runtime,
        reader.basis.origin,
        execution,
        subject,
        reader.layout.member_kind,
        reader.layout.definition,
        key,
        None,
        Some(&reader.allocation),
        Some(&control),
    );
    super::aggregate::accept(selected, reader.work, subject, reader.interruption)
}

pub(super) fn complete(
    census: ProjectedCensus,
    meaning: &ApplicationQueryComponentMeaning,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    plan: &ReadPlan<'_>,
    work: &mut RootSelectionWork<'_>,
) -> Result<BoundedRootSelection, Denial> {
    let allocation = Arc::clone(census.body.allocation());
    let meaning = sources::retain_meaning(execution, &allocation, plan.name, meaning)?;
    let source = sources::make_source(execution, plan, &meaning, census.body)?;
    let mut per_carrier = BTreeMap::new();
    for row in &census.rows {
        work.checkpoint(plan.name)?;
        if !per_carrier.contains_key(row) {
            allocation
                .claim_tree::<(EntityId, Arc<WorthQueryObservedRootSelection>)>(
                    execution,
                    per_carrier.len(),
                )
                .map_err(|cause| {
                    super::super::super::denial::relational_read_denial(cause, plan.name)
                })?;
            per_carrier.insert(*row, Arc::clone(&source));
        }
    }
    Ok(BoundedRootSelection {
        candidates: census.rows,
        selected_predicate_sources: Vec::new(),
        root_path_source: Some(per_carrier),
        result_set_source: Some(source),
        ordering_comparisons: 0,
        examined_candidates: work.predicate_records_examined,
        predicate_work_units: work.predicate_work_units,
        work_units: work.work_units,
        predicate_index_generation: None,
        reads: work.reads,
        root_path_steps: work.take_steps(),
    })
}
