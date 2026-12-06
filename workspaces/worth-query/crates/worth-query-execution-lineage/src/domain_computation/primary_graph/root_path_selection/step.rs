//! One-hop physical traversal and predecessor custody in either authored direction.
use super::super::{
    read_observation::WorthQueryInvariantProjectionWork,
    schema_layout::WorthQueryPrimaryRelationLayout,
};
use super::*;
use worth_relational::facade::runtime::RelationalAdjacencyDirection;
pub fn advance<E, Phase>(
    basis: &RootPathReadBasis<'_, '_, '_, Phase>,
    layout: &WorthQueryPrimaryRelationLayout,
    located: PathStep<'_>,
    frontier: &mut Frontier,
    ports: &mut RootPathReadPorts<'_, E>,
    selected: &mut RootPathSelectionBuilder,
    endpoint_filter: Option<&dyn Fn(EntityId) -> bool>,
) -> Result<Frontier, RootPathReadDenial<E>> {
    let subject = located.step.relation();
    selected
        .admit_frontier_keys(basis.execution, frontier.len())
        .map_err(|cause| RootPathReadDenial::native(subject, cause))?;
    let anchors = frontier.keys().copied().collect::<BTreeSet<_>>();
    let direction = match located.direction {
        RelationDirection::Forward => RelationalAdjacencyDirection::Outgoing,
        RelationDirection::Reverse => RelationalAdjacencyDirection::Incoming,
    };
    for (&anchor, source) in &mut *frontier {
        if !source.has_adjacency(anchor, layout.kind, direction) {
            ports.notify(RootPathReadObservation::SourceRead { subject })?;
        }
        let observed = source
            .observe_adjacency(
                basis.execution,
                &basis.projection,
                anchor,
                layout.kind,
                direction,
            )
            .map_err(|cause| RootPathReadDenial::source(subject, cause))?;
        if let Some(set_source) = &mut selected.set_source
            && set_source
                .record_adjacency(basis.execution, observed)
                .map_err(|cause| RootPathReadDenial::native(subject, cause))?
        {
            ports.notify(RootPathReadObservation::SourceCopy { units: 1, subject })?;
        }
    }
    ports.check(subject)?;
    let read = match located.direction {
        RelationDirection::Forward => basis.runtime.bounded_outgoing_relations_for_frontier(
            basis.execution,
            &anchors,
            layout.kind,
            None,
        ),
        RelationDirection::Reverse => basis.runtime.bounded_incoming_relations_for_frontier(
            basis.execution,
            &anchors,
            layout.kind,
            None,
        ),
    }
    .map_err(|stop| RootPathReadDenial::frontier(subject, stop))?;
    let lists = read.adjacency_lists_read();
    let mut examined = read.relation_records_examined();
    let (mut records, _reservation) = read.into_records_with_reservation();
    if let Some(contains) = endpoint_filter {
        records.retain(|record| contains(match located.direction {
            RelationDirection::Forward => record.target,
            RelationDirection::Reverse => record.source,
        }));
        examined = records.len();
    }
    ports.notify(RootPathReadObservation::Adjacency {
        lists,
        records: examined,
        endpoints: records.len(),
        subject,
    })?;
    let mut reads = WorthQueryInvariantProjectionWork::default();
    reads.record_adjacencies(lists, examined);
    ports.notify(located.completed(reads))?;
    let mut next = BTreeMap::new();
    for record in records {
        ports.check(subject)?;
        let (anchor, endpoint) = match located.direction {
            RelationDirection::Forward => (record.source, record.target),
            RelationDirection::Reverse => (record.target, record.source),
        };
        if next.contains_key(&endpoint) {
            continue;
        }
        let predecessor = frontier
            .get(&anchor)
            .ok_or_else(|| RootPathReadDenial::traversal(subject))?;
        ports.notify(RootPathReadObservation::SourceCopy {
            units: predecessor.source_count(),
            subject,
        })?;
        selected
            .admit_frontier_entry(basis.execution, next.len())
            .map_err(|cause| RootPathReadDenial::native(subject, cause))?;
        let mut source = predecessor
            .copy_for_step(basis.execution)
            .map_err(|cause| RootPathReadDenial::native(subject, cause))?;
        source
            .observe_entity(basis.execution, endpoint)
            .map_err(|cause| RootPathReadDenial::native(subject, cause))?;
        next.insert(endpoint, source);
    }
    Ok(next)
}
