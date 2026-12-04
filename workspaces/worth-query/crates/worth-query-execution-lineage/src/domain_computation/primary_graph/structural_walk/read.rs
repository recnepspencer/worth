//! Invoke Native and retain only the complete body returned by that invocation.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::WorthQuerySourceCurrentnessFailure as Failure;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::RelationDirection;
use worth_relational::facade::read::{
    BoundedPinnedStructuralWalk, PinnedStructuralWalkBudget, PinnedStructuralWalkLimit,
};
use worth_relational::facade::{
    identity::{EntityId, KindId},
    read::RelationalReadDenial,
    runtime::{
        PinnedStructuralWalkDenial, PinnedStructuralWalkDenialKind, PinnedStructuralWalkScope,
        RelationalPinnedRead, RelationalPinnedReadAdmissionDenial, RelationalRuntime,
    },
};

/// Exact query meaning, not an admission or permission to manufacture evidence.
pub struct StructuralWalkQuery<'a> {
    pub relation: &'a str,
    pub roots: &'a [EntityId],
    pub entity_kind: KindId,
    pub relation_kind: KindId,
    pub direction: RelationDirection,
    pub maximum_work: Option<usize>,
    pub control: Option<&'a dyn Fn() -> Result<(), Cause>>,
}

impl StructuralWalkObservation {
    pub fn read(
        pin: &RelationalPinnedRead,
        execution: &ExecutionRequest<'_, '_>,
        query: StructuralWalkQuery<'_>,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Arc<Self>, PinnedStructuralWalkDenial> {
        Self::read_projected(pin, crate::domain_computation::primary_graph::projection_read_origin::ProjectionReadOriginRef::Committed(pin.snapshot()), execution, query, context)
    }
    pub fn read_projected<Phase>(
        pin: &RelationalPinnedRead<Phase>,
        origin: crate::domain_computation::primary_graph::projection_read_origin::ProjectionReadOriginRef<'_>,
        execution: &ExecutionRequest<'_, '_>,
        query: StructuralWalkQuery<'_>,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Arc<Self>, PinnedStructuralWalkDenial> {
        let native = pin.complete_relation_walk(execution, walk_scope(&query))?;
        Self::retain_pinned(native, origin, execution, &query, context)
    }

    pub(crate) fn read_bounded<Phase>(
        pin: &RelationalPinnedRead<Phase>,
        origin: crate::domain_computation::primary_graph::projection_read_origin::ProjectionReadOriginRef<'_>,
        execution: &ExecutionRequest<'_, '_>,
        query: StructuralWalkQuery<'_>,
        limits: PinnedStructuralWalkBudget,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Arc<Self>, BoundedWalkStop> {
        match pin.bounded_relation_walk(execution, walk_scope(&query), limits)? {
            BoundedPinnedStructuralWalk::Complete(native) => Ok(Self::retain_pinned(
                native, origin, execution, &query, context,
            )?),
            BoundedPinnedStructuralWalk::BudgetExhausted {
                limit,
                reads,
                work_units,
            } => Err(BoundedWalkStop::Limit {
                limit,
                reads,
                work: work_units,
            }),
        }
    }

    fn retain_pinned(
        native: worth_relational::facade::runtime::PinnedStructuralWalk,
        origin: crate::domain_computation::primary_graph::projection_read_origin::ProjectionReadOriginRef<'_>,
        execution: &ExecutionRequest<'_, '_>,
        query: &StructuralWalkQuery<'_>,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Arc<Self>, PinnedStructuralWalkDenial> {
        // These observations survive any later header or final-handoff failure.
        let reads = native.reads();
        let work = native.work_units();
        Self::retain(
            WalkBacking::Walk(native),
            origin.retained(),
            execution,
            query,
            context,
        )
        .map_err(|cause| PinnedStructuralWalkDenial {
            kind: PinnedStructuralWalkDenialKind::Read(cause),
            endpoint: None,
            reads,
            work,
        })
    }

    pub fn refresh_on_pin_at_roots<Phase>(
        &self,
        pin: &RelationalPinnedRead<Phase>,
        origin: crate::domain_computation::primary_graph::projection_read_origin::ProjectionReadOriginRef<'_>,
        execution: &ExecutionRequest<'_, '_>,
        roots: &[EntityId],
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Arc<Self>, PinnedStructuralWalkDenial> {
        Self::read_projected(
            pin,
            origin,
            execution,
            StructuralWalkQuery {
                relation: self.query.relation(),
                roots,
                entity_kind: self.query.entity_kind(),
                relation_kind: self.query.relation_kind(),
                direction: self.query.direction(),
                maximum_work: None,
                control: None,
            },
            context,
        )
    }
    /// Lower the orbit's actual Native evidence into the ordinary walk commitment.
    pub fn from_orbit(
        aggregate: Arc<super::super::aggregate_observation::AggregateObservation>,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<Arc<Self>, Cause> {
        let root = aggregate.native().anchor();
        let key = aggregate.key();
        let query = StructuralWalkQuery {
            relation: key.subject(),
            roots: std::slice::from_ref(&root),
            entity_kind: key.entity_kind(),
            relation_kind: key
                .selection
                .orbit_relation()
                .ok_or(Cause::ExpectedIdentitiesNotCanonical)?,
            direction: RelationDirection::Forward,
            maximum_work: None,
            control,
        };
        if aggregate.native().successor_walk().is_none() {
            return Err(Cause::ExpectedIdentitiesNotCanonical);
        }
        Self::retain(
            WalkBacking::Orbit(Arc::clone(&aggregate)),
            aggregate.source().clone(),
            execution,
            &query,
            context,
        )
    }

    fn retain(
        backing: WalkBacking,
        origin: crate::domain_computation::primary_graph::projection_read_origin::ProjectionReadOrigin,
        execution: &ExecutionRequest<'_, '_>,
        query: &StructuralWalkQuery<'_>,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Arc<Self>, Cause> {
        let native = backing.native();
        let mut count = 0usize;
        for visit in native.visits() {
            Self::checkpoint(context)?;
            if let Some(control) = query.control {
                control()?;
            }
            if visit.distance != 0 {
                break;
            }
            count = count.checked_add(1).ok_or(Cause::ChargedBytesOverflow)?;
        }
        let bytes = count
            .checked_mul(size_of::<EntityId>())
            .and_then(|n| n.checked_add(query.relation.len()))
            .and_then(|n| n.checked_add(size_of::<key::Parameters>() + 4 * size_of::<usize>()))
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(Cause::ChargedBytesOverflow)?;
        let memory = memory::reserve(execution, context.has_accounting(), bytes)?;
        let mut roots = Vec::new();
        roots
            .try_reserve_exact(count)
            .map_err(|_| Cause::AllocationFailed)?;
        for visit in &native.visits()[..count] {
            Self::checkpoint(context)?;
            if let Some(control) = query.control {
                control()?;
            }
            roots.push(visit.entity.entity_id);
        }
        let control = query.control;
        let query = StructuralWalkKey(Arc::new(key::Parameters {
            relation: Arc::from(query.relation),
            entity_kind: query.entity_kind,
            relation_kind: query.relation_kind,
            direction: query.direction,
            roots,
            _memory: memory,
        }));
        let memory = memory::reserve(
            execution,
            context.has_accounting(),
            u64::try_from(
                worth_foundational::allocation_layout::arc_bytes::<Self>()
                    .expect("sized Arc layout"),
            )
            .ok()
            .and_then(|n| {
                n.checked_add(origin.committed_snapshot().map_or(0, |snapshot| {
                    snapshot.branch_id().owned_retained_bytes() as u64
                }))
            })
            .ok_or(Cause::ChargedBytesOverflow)?,
        )?;
        Self::checkpoint(context)?;
        if let Some(control) = control {
            control()?;
        }
        let commitment = native.named_commitment_digest(
            b"worth-query:complete-structural-source:v1",
            query.relation(),
            || {
                Self::checkpoint(context)?;
                if let Some(control) = control {
                    control()?;
                }
                Ok::<_, Cause>(())
            },
        )?;
        Ok(Arc::new(Self {
            query,
            native: backing,
            commitment,
            snapshot: origin,
            _memory: memory,
        }))
    }
}

mod court_doors_for_test;

impl StructuralWalkObservation {
    pub fn remains_equal(
        &self,
        runtime: &RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
    ) -> Result<bool, Failure> {
        let result = execution.run_native_with_checkpoint(|context| {
            let pin = runtime
                .read_truth()
                .pin_read_capability(snapshot, &[], execution)
                .map_err(|stop| match stop {
                    RelationalPinnedReadAdmissionDenial::Request(stop) => Failure::Execution(stop),
                    _ => Failure::Unavailable,
                })?;
            self.remains_equal_at(&pin, execution, context, None)
        });
        match result {
            Ok((value, _)) => value,
            Err(stop) => Err(Failure::Execution(stop.into())),
        }
    }

    pub fn remains_equal_at(
        &self,
        pin: &RelationalPinnedRead,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<bool, Failure> {
        self.remains_equal_on_pin(pin, pin.snapshot().into(), execution, context, control)
    }
    pub fn remains_equal_on_pin<Phase>(
        &self,
        pin: &RelationalPinnedRead<Phase>,
        origin: crate::domain_computation::primary_graph::projection_read_origin::ProjectionReadOriginRef<'_>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<bool, Failure> {
        // The Query origin can name an applied image as well as a committed
        // one. Equal owner-issued origins admit the immutable-source shortcut.
        if self.source() == &origin {
            for _ in 0..2 {
                Self::checkpoint(context).map_err(Failure::Execution)?;
                if let Some(control) = control {
                    control().map_err(Failure::Execution)?;
                }
            }
            return Ok(true);
        }
        let result = match control {
            Some(control) => self
                .native()
                .remains_equal_on_pin_with_control(pin, execution, control),
            None => self.native().remains_equal_on_pin(pin, execution),
        };
        result.map_err(|denial| match denial {
            RelationalReadDenial::Execution(cause) => Failure::Execution(cause),
            RelationalReadDenial::StructuralWalkLimit => Failure::WorkBudgetExceeded,
            RelationalReadDenial::SymbolUnavailable(_) => Failure::Unavailable,
        })
    }
}

pub(crate) enum BoundedWalkStop {
    Native(PinnedStructuralWalkDenial),
    Limit {
        limit: PinnedStructuralWalkLimit,
        reads: worth_relational::facade::runtime::PinnedStructuralWalkReads,
        work: usize,
    },
}

impl From<PinnedStructuralWalkDenial> for BoundedWalkStop {
    fn from(denial: PinnedStructuralWalkDenial) -> Self {
        Self::Native(denial)
    }
}

fn walk_scope<'a>(query: &StructuralWalkQuery<'a>) -> PinnedStructuralWalkScope<'a> {
    let mut scope = PinnedStructuralWalkScope::new(
        query.roots,
        query.entity_kind,
        query.relation_kind,
        query.direction,
    )
    .with_work_limit(query.maximum_work);
    if let Some(control) = query.control {
        scope = scope.with_control(control);
    }
    scope
}
