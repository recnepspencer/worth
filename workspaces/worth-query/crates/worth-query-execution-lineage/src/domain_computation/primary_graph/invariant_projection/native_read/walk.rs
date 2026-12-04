//! Structural walk execution consumes borrowed root facts without schema instantiation.
use super::*;
use crate::domain_computation::primary_graph::structural_walk::{
    memory, BoundedWalkStop, StructuralWalkObservation, StructuralWalkQuery,
};
use worth_execution::{MapKernelContext, WorkCeilingDenial};
use worth_query_declaration::facade::application_schema::RelationDirection;
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial as Denial;
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenialKind as Kind;
use worth_relational::facade::{
    runtime::{PinnedStructuralWalkDenialKind, PinnedStructuralWalkReads},
    transactions::RelationalExecutionDenialCause as Cause,
};
pub trait WalkRoots {
    fn root_count(&self) -> usize;
    fn get(&self, index: usize) -> NativeIdentity<'_>;
}
pub struct TypedRoots<'a, S, E>(pub &'a [WorthQueryInvariantEntityIdentity<S, E>]);
impl<S, E> WalkRoots for TypedRoots<'_, S, E> {
    fn root_count(&self) -> usize {
        self.0.len()
    }
    fn get(&self, index: usize) -> NativeIdentity<'_> {
        self.0[index].native_identity()
    }
}
struct OneRoot<'a>(NativeIdentity<'a>);
impl WalkRoots for OneRoot<'_> {
    fn root_count(&self) -> usize {
        1
    }
    fn get(&self, _index: usize) -> NativeIdentity<'_> {
        self.0
    }
}
impl NativeRead<'_, '_> {
    pub fn closure(
        &mut self,
        relation: &str,
        entity: &str,
        direction: RelationDirection,
        roots: &dyn WalkRoots,
        limits: Option<super::super::WorthQueryRelationWalkLimits>,
    ) -> Result<Arc<StructuralWalkObservation>, Denial> {
        let execution = *self.execution;
        let result = execution.run_native_with_checkpoint(|context| {
            let observation =
                self.read_walk(relation, entity, direction, roots, limits, context)?;
            self.scope
                .admit_walk(observation.native().visits(), &execution, context)
                .map_err(|cause| self.walk_stop(cause, relation))?;
            Ok(observation)
        });
        match result {
            Ok((answer, _)) => answer,
            Err(stop) => Err(self.walk_stop(Cause::from(stop), relation)),
        }
    }
    pub fn reaches(
        &mut self,
        relation: &str,
        source: &str,
        destination: &str,
        from: NativeIdentity<'_>,
        to: NativeIdentity<'_>,
    ) -> Result<bool, Denial> {
        if !self.local(to, destination) || to.kind != from.kind {
            return Err(Denial::new(Kind::ForeignIdentity, relation));
        }
        let execution = *self.execution;
        let subject = relation;
        let result = execution.run_native_with_checkpoint(|context| {
            let walk = self.closure(
                relation,
                source,
                RelationDirection::Forward,
                &OneRoot(from),
                None,
            )?;
            for visit in walk.native().visits() {
                self.walk_checkpoint(context, subject)?;
                if visit.entity.entity_id == to.entity_id {
                    return Ok(true);
                }
            }
            Ok(false)
        });
        match result {
            Ok((answer, _)) => answer,
            Err(stop) => Err(self.walk_stop(Cause::from(stop), subject)),
        }
    }
    fn read_walk(
        &mut self,
        relation: &str,
        entity: &str,
        direction: RelationDirection,
        roots: &dyn WalkRoots,
        limits: Option<super::super::WorthQueryRelationWalkLimits>,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Arc<StructuralWalkObservation>, Denial> {
        let layout = self
            .layout
            .relation(relation)
            .cloned()
            .ok_or_else(|| Denial::new(Kind::RelationNotInstalled, relation))?;
        if layout.from != layout.to {
            return Err(Denial::new(Kind::EndpointUnavailable, relation));
        }
        for index in 0..roots.root_count() {
            let root = roots.get(index);
            self.walk_checkpoint(context, relation)?;
            if !self.local(root, entity) || root.kind != layout.from {
                return Err(Denial::new(Kind::ForeignIdentity, relation));
            }
        }
        let bytes = roots
            .root_count()
            .checked_mul(std::mem::size_of::<EntityId>())
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| self.walk_stop(Cause::ChargedBytesOverflow, relation))?;
        // The lowering vector drops before this original temporary reservation.
        let _memory = memory::reserve(self.execution, context.has_accounting(), bytes)
            .map_err(|cause| self.walk_stop(cause, relation))?;
        let mut seeds = Vec::new();
        seeds
            .try_reserve_exact(roots.root_count())
            .map_err(|_| self.walk_stop(Cause::AllocationFailed, relation))?;
        for index in 0..roots.root_count() {
            let root = roots.get(index);
            self.walk_checkpoint(context, relation)?;
            seeds.push(root.entity_id);
        }
        let pin = self
            .native
            .pin_recorded(self.snapshot, self.execution)
            .map_err(|denial| match denial {
                worth_relational::facade::runtime::RelationalPinnedReadAdmissionDenial::Request(
                    stop,
                ) => self.walk_stop(stop, relation),
                _ => Denial::new(Kind::EndpointUnavailable, relation),
            })?;
        let origin = self.native.origin(self.snapshot);
        let query = StructuralWalkQuery {
            relation,
            roots: &seeds,
            entity_kind: layout.from,
            relation_kind: layout.kind,
            direction,
            maximum_work: self.budget.remaining(),
            control: None,
        };
        let observed = match limits {
            Some(limits) => StructuralWalkObservation::read_bounded(
                &pin,
                origin,
                self.execution,
                query,
                limits,
                context,
            ),
            None => StructuralWalkObservation::read_projected(
                &pin,
                origin,
                self.execution,
                query,
                context,
            )
            .map_err(BoundedWalkStop::from),
        };
        let (reads, work) = match &observed {
            Ok(walk) => (walk.native().reads(), walk.native().work_units()),
            Err(BoundedWalkStop::Native(denial)) => (denial.reads, denial.work),
            Err(BoundedWalkStop::Limit { reads, work, .. }) => (*reads, *work),
        };
        self.record_walk_reads(reads);
        if !self.budget.consume(work) {
            return Err(Denial::new(Kind::WorkBudgetExceeded, relation));
        }
        match (&observed, self.native.footprint()) {
            (Ok(walk), Some(recorder)) => {
                let direction = super::super::read_basis::footprint::direction(direction);
                for visit in walk.native().visits() {
                    recorder.adjacency(visit.entity.entity_id, layout.kind, direction);
                }
            }
            // A stopped walk saw rows its answer does not retain.
            (Err(_), Some(recorder)) => recorder.untracked(),
            (_, None) => {}
        }
        let walk = match observed {
            Ok(walk) => walk,
            Err(BoundedWalkStop::Limit { limit, .. }) => {
                return Err(Denial::new(Kind::WalkBoundExhausted(limit), relation));
            }
            Err(BoundedWalkStop::Native(denial)) => {
                return Err(match denial.kind {
                    PinnedStructuralWalkDenialKind::Read(cause) => self.walk_stop(cause, relation),
                    PinnedStructuralWalkDenialKind::WorkLimitExceeded => {
                        self.budget.mark_exceeded();
                        Denial::new(Kind::WorkBudgetExceeded, relation)
                    }
                    PinnedStructuralWalkDenialKind::EndpointUnavailable => {
                        Denial::new(Kind::EndpointUnavailable, relation)
                    }
                    _ => Denial::new(Kind::EndpointUnavailable, relation),
                });
            }
        };
        Ok(walk)
    }
    fn record_walk_reads(&mut self, reads: PinnedStructuralWalkReads) {
        self.work
            .record_adjacencies(reads.adjacency_lists, reads.relation_records);
        self.work.record_endpoints(reads.entity_records);
    }
    fn walk_checkpoint(
        &mut self,
        context: &mut MapKernelContext<'_, '_>,
        subject: &str,
    ) -> Result<(), Denial> {
        let admitted = if context.has_accounting() {
            context.checkpoint(1)
        } else {
            context.poll()
        };
        admitted
            .map_err(|stop| self.walk_stop(Cause::from(WorkCeilingDenial::Stopped(stop)), subject))
    }
}
