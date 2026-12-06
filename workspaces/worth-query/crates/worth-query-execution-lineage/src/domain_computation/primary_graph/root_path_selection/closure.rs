//! Complete Native closure retains the actual body and predecessor provenance.
use super::super::{
    read_observation::WorthQueryInvariantProjectionWork,
    schema_layout::WorthQueryPrimaryRelationLayout,
    structural_walk::{
        memory, StructuralWalkDependencies, StructuralWalkObservation, StructuralWalkQuery,
    },
};
use super::*;
use std::{cell::RefCell, sync::Arc};
use worth_relational::facade::runtime::{PinnedStructuralWalk, PinnedStructuralWalkScope};
use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;

enum Walk {
    Complete(Arc<StructuralWalkObservation>),
    Disclosed(PinnedStructuralWalk),
}

impl Walk {
    fn native(&self) -> &PinnedStructuralWalk {
        match self {
            Self::Complete(body) => body.native(),
            Self::Disclosed(body) => body,
        }
    }
}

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
    if layout.from != layout.to {
        return Err(RootPathReadDenial::traversal(subject));
    }
    selected
        .activate_source_allocation(basis.execution, frontier)
        .map_err(|cause| RootPathReadDenial::source(subject, cause))?;
    let checkpoint = ports.checkpoint;
    let original_stop = RefCell::new(None);
    let control = || match checkpoint(subject) {
        Ok(()) => Ok(()),
        Err(stop) => {
            if original_stop.borrow().is_none() {
                *original_stop.borrow_mut() = Some(stop);
            }
            Err(Cause::NestedStopped)
        }
    };
    let result = basis.execution.run_native_with_checkpoint(|context| {
        let bytes = frontier
            .len()
            .checked_mul(size_of::<EntityId>())
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| RootPathReadDenial::native(subject, Cause::ChargedBytesOverflow))?;
        let _roots_memory = memory::reserve(basis.execution, context.has_accounting(), bytes)
            .map_err(|cause| RootPathReadDenial::native(subject, cause))?;
        let mut roots = Vec::new();
        roots
            .try_reserve_exact(frontier.len())
            .map_err(|_| RootPathReadDenial::native(subject, Cause::AllocationFailed))?;
        for root in frontier.keys() {
            ports.check(subject)?;
            StructuralWalkObservation::checkpoint(context)
                .map_err(|cause| RootPathReadDenial::native(subject, cause))?;
            roots.push(*root);
        }
        let observed = if let Some(contains) = endpoint_filter {
            let scope = PinnedStructuralWalkScope::new(&roots, layout.from, layout.kind, located.direction)
                .with_control(&control)
                .with_endpoint_filter(contains);
            basis.runtime.complete_relation_walk(basis.execution, scope).map(Walk::Disclosed)
        } else {
            StructuralWalkObservation::read_projected(
                basis.runtime,
                basis.origin,
                basis.execution,
                StructuralWalkQuery {
                    relation: subject,
                    roots: &roots,
                    entity_kind: layout.from,
                    relation_kind: layout.kind,
                    direction: located.direction,
                    maximum_work: None,
                    control: Some(&control),
                },
                context,
            ).map(Walk::Complete)
        };
        let (reads, units) = match &observed {
            Ok(body) => (body.native().reads(), body.native().work_units()),
            Err(stop) => (stop.reads, stop.work),
        };
        let units = if endpoint_filter.is_some() {
            // Native meters the physical reads. Query evidence describes the
            // induced walk, including only the admitted edges and endpoints.
            reads.adjacency_lists.saturating_add(reads.relation_records).saturating_add(reads.entity_records)
        } else {
            units
        };
        // Acquired Native work is reported before either the original caller's
        // stop or any later adapter/physical denial can return.
        let charged = ports.notify(RootPathReadObservation::Walk {
            reads,
            units,
            subject,
        });
        if let Some(stop) = original_stop.borrow_mut().take() {
            return Err(RootPathReadDenial::Adapter(stop));
        }
        charged?;
        let body = observed.map_err(|stop| RootPathReadDenial::Walk {
            subject: subject.to_owned(),
            kind: stop.kind,
        })?;
        ports.check(subject)?;
        let mut step_reads = WorthQueryInvariantProjectionWork::default();
        step_reads.record_adjacencies(reads.adjacency_lists, reads.relation_records);
        step_reads.record_endpoints(reads.entity_records);
        ports.notify(located.completed(step_reads))?;
        let prior = frontier
            .first_key_value()
            .and_then(|(_, source)| source.walks());
        let dependencies = match &body {
            Walk::Complete(body) => {
                if let Some(source) = &mut selected.set_source {
                    source
                        .record_walk(body, basis.execution, context)
                        .map_err(|cause| RootPathReadDenial::native(subject, cause))?;
                    ports.notify(RootPathReadObservation::SourceCopy { units: 1, subject })?;
                }
                Some(StructuralWalkDependencies::append(prior, body, basis.execution, context)
                    .map_err(|cause| RootPathReadDenial::native(subject, cause))?)
            }
            Walk::Disclosed(_) => None,
        };
        let mut next = BTreeMap::new();
        for visit in body.native().visits() {
            ports.check(subject)?;
            StructuralWalkObservation::checkpoint(context)
                .map_err(|cause| RootPathReadDenial::native(subject, cause))?;
            let predecessor = frontier
                .get(&visit.root)
                .ok_or_else(|| RootPathReadDenial::traversal(subject))?;
            let same_prefix = match (prior, predecessor.walks()) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            };
            if !same_prefix {
                return Err(RootPathReadDenial::traversal(subject));
            }
            ports.notify(RootPathReadObservation::SourceCopy {
                units: predecessor.source_count() + usize::from(dependencies.is_some()),
                subject,
            })?;
            selected
                .admit_frontier_entry(basis.execution, next.len())
                .map_err(|cause| RootPathReadDenial::native(subject, cause))?;
            let mut source = predecessor
                .copy_for_step(basis.execution)
                .map_err(|cause| RootPathReadDenial::native(subject, cause))?;
            source
                .observe_entity(basis.execution, visit.entity.entity_id)
                .map_err(|cause| RootPathReadDenial::native(subject, cause))?;
            if let Some(dependencies) = &dependencies {
                source.set_walks(Arc::clone(dependencies));
            }
            next.insert(visit.entity.entity_id, source);
        }
        ports.check(subject)?;
        Ok(next)
    });
    let result = match result {
        Ok((value, _)) => value,
        Err(stop) => Err(RootPathReadDenial::native(subject, stop.into())),
    };
    ports.check(subject)?;
    result
}
