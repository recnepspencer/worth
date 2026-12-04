//! Private aggregate positions compose genuine immutable Native/World successors.
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use worth_query_declaration::facade::{
    application_query::{ApplicationHistoryQueryBinding, HistoryRefValue},
    application_schema::ApplicationSchema,
};
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_relational::facade::history::RelationalCanonicalRecordHistoryCursor;
use worth_runtime_world::facade::{ProductExactHistoryCursor, ProductExactHistoryPage};

use super::{
    storage, WorthQueryApplicationHistoryDenial as Denial,
    WorthQueryCapturedApplicationHistorySubjects,
};

/// A pinned history position. It retains provenance and position, never read permission.
pub struct WorthQueryApplicationHistoryCursor<
    Schema: ApplicationSchema,
    History: ApplicationHistoryQueryBinding<Schema>,
> {
    pub(crate) source: Arc<HistoryCursorSource<Schema, History>>,
    pub(crate) position: HistoryPosition,
    sequence: u64,
}

pub struct HistoryCursorSource<
    Schema: ApplicationSchema,
    History: ApplicationHistoryQueryBinding<Schema>,
> {
    pub subjects: WorthQueryCapturedApplicationHistorySubjects<Schema, History>,
    ordinal: u64,
    pub target: crate::basis::WorthQueryProductObservationLease,
    _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

pub enum HistoryPosition {
    World(Arc<RetainedWorldCursor>),
    Native {
        world: Arc<RetainedWorldPage>,
        after_world: Arc<RetainedWorldCursor>,
        cursor: RelationalCanonicalRecordHistoryCursor,
    },
    Complete,
}

pub struct RetainedWorldCursor {
    pub cursor: ProductExactHistoryCursor,
    _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

pub struct RetainedWorldPage {
    pub page: ProductExactHistoryPage,
    _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

impl RetainedWorldCursor {
    pub fn retain(
        execution: worth_execution::ExecutionRequest<'_, '_>,
        cursor: ProductExactHistoryCursor,
    ) -> Result<Arc<Self>, Denial> {
        let memory = storage::retain(execution, storage::arc_bytes::<Self>())?;
        Ok(Arc::new(Self {
            cursor,
            _memory: memory,
        }))
    }
}
impl RetainedWorldPage {
    pub fn retain(
        execution: worth_execution::ExecutionRequest<'_, '_>,
        page: ProductExactHistoryPage,
    ) -> Result<Arc<Self>, Denial> {
        let memory = storage::retain(execution, storage::arc_bytes::<Self>())?;
        Ok(Arc::new(Self {
            page,
            _memory: memory,
        }))
    }
}

impl<Schema: ApplicationSchema, History: ApplicationHistoryQueryBinding<Schema>>
    WorthQueryApplicationHistoryCursor<Schema, History>
{
    pub(crate) fn open(
        execution: worth_execution::ExecutionRequest<'_, '_>,
        application: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        subjects: WorthQueryCapturedApplicationHistorySubjects<Schema, History>,
        target: crate::basis::WorthQueryProductObservationLease,
        maximum_owned_bytes: usize,
    ) -> Result<Self, Denial> {
        let source_bytes = storage::arc_bytes::<HistoryCursorSource<Schema, History>>();
        let has_subjects = subjects.owner.native.is_some();
        let bytes = if has_subjects {
            storage::add(&[
                source_bytes,
                storage::arc_bytes::<RetainedWorldCursor>(),
                ProductExactHistoryCursor::opening_backing_bytes(),
            ])?
        } else {
            source_bytes
        };
        storage::require(bytes, maximum_owned_bytes)?;
        let memory = storage::retain(execution, source_bytes)?;
        let position = if has_subjects {
            let cursor = application
                .product_runtime
                .open_exact_product_history(execution, &target)
                .map_err(Denial::World)?;
            HistoryPosition::World(RetainedWorldCursor::retain(execution, cursor)?)
        } else {
            HistoryPosition::Complete
        };
        static NEXT_CURSOR: AtomicU64 = AtomicU64::new(0);
        #[allow(
            deprecated,
            reason = "fetch_update supports the workspace Rust 1.94 minimum"
        )]
        let ordinal = NEXT_CURSOR
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .map_err(|_| Denial::SizeOverflow)?;
        Ok(Self {
            source: Arc::new(HistoryCursorSource {
                ordinal,
                subjects,
                target,
                _memory: memory,
            }),
            position,
            sequence: 0,
        })
    }

    pub(crate) fn successor(&self, position: HistoryPosition) -> Result<Self, Denial> {
        Ok(Self {
            source: Arc::clone(&self.source),
            position,
            sequence: self.sequence.checked_add(1).ok_or(Denial::SizeOverflow)?,
        })
    }

    /// Reference for this retained position. It grants no disclosure authority.
    pub fn continuation(&self) -> Option<HistoryRefValue> {
        if matches!(self.position, HistoryPosition::Complete) || self.sequence == 0 {
            return None;
        }
        Some(super::reference::blind_reference(
            b"continuation",
            [self.source.ordinal, self.sequence],
        ))
    }

    pub(crate) fn matches_reference(&self, reference: Option<HistoryRefValue>) -> bool {
        if self.sequence == 0 {
            return reference.is_none();
        }
        reference.is_some() && self.continuation() == reference
    }
}
