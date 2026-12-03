//! Deferred source-observation and receipt materialization for warm standing
//! point reads (`proofs/lean/warm_point_read/`).
//!
//! All security, freshness, index-currency, scope-resolution, lifecycle, and
//! field-projection checks complete synchronously before `execute()` returns.
//! Only descriptive `ObservedSource`, `ObservedResultSet`, `RequestAffinity`,
//! `AccessReceipt`, and `ApplicationQueryObservation` artifacts are
//! materialized on first inspection from the immutable facts captured at the
//! exact read snapshot.
use std::marker::PhantomData;
use std::sync::{Arc, OnceLock};
use std::time::Instant;
use worth_foundational::facade::{AspectValue, CanonicalDigestId};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_installation::facade::{
    WorthQueryCanonicalWorkEvidence, WorthQueryInstalledApplicationQueryIdentity,
};
use worth_relational::facade::{
    branch::RelationalBranchBasisDescriptor,
    identity::{EntityId, VersionId},
    indexes::DerivedIndexGenerationId,
    runtime::RelationalFieldRevision,
    snapshots::SnapshotId,
};

use super::StandingPointReadEntry;
use crate::basis::WorthQueryProductBranchReadIdentity;
use crate::domain_computation::primary_graph::{
    application_output_demand::OriginalSettledProducerObservation,
    application_query::{
        access_receipt::WorthQueryApplicationQueryAccessReceipt,
        admitted_result::WorthQueryApplicationQueryRequestAffinity,
        observed_source::{
            source_identity::WorthQueryObservedSourceMeaningRegistry, WorthQueryObservedResultSet,
            WorthQueryObservedSource,
        },
    },
    causal_inspection::WorthQueryApplicationQueryObservation,
};

mod materialize;

/// Inline stack storage for up to 4 projected scalar field revisions
/// (zero heap allocations for typical point reads such as `AccountRead`).
#[derive(Clone)]
pub enum SmallFieldRevisions {
    Inline {
        len: u8,
        slots: [Option<RelationalFieldRevision>; 4],
    },
    Heap(Vec<Option<RelationalFieldRevision>>),
}

impl SmallFieldRevisions {
    pub fn with_capacity(count: usize) -> Self {
        if count <= 4 {
            Self::Inline {
                len: 0,
                slots: [None; 4],
            }
        } else {
            Self::Heap(Vec::with_capacity(count))
        }
    }

    pub fn push(&mut self, revision: Option<RelationalFieldRevision>) {
        match self {
            Self::Inline { len, slots } if (*len as usize) < 4 => {
                slots[*len as usize] = revision;
                *len += 1;
            }
            Self::Inline { len, slots } => {
                let mut vec = Vec::with_capacity(*len as usize + 1);
                vec.extend_from_slice(&slots[..*len as usize]);
                vec.push(revision);
                *self = Self::Heap(vec);
            }
            Self::Heap(vec) => vec.push(revision),
        }
    }

    pub fn as_slice(&self) -> &[Option<RelationalFieldRevision>] {
        match self {
            Self::Inline { len, slots } => &slots[..*len as usize],
            Self::Heap(vec) => vec.as_slice(),
        }
    }
}

/// Zero-allocation summary used by `worth-query-publication` to construct
/// `WorthQueryApplicationQueryPublicationReceipt` without formatting hex strings
/// or materializing unused source observations.
#[derive(Clone)]
pub struct StandingPointReadReceiptSummary {
    pub query_identity: WorthQueryInstalledApplicationQueryIdentity,
    pub parameter_binding_identity: CanonicalDigestId,
    pub runtime_instance_id: u64,
    pub branch_name: Arc<str>,
    pub snapshot_id: u64,
    pub basis_version: u64,
    pub projected_field_count: usize,
    pub publication_canonical_work: WorthQueryCanonicalWorkEvidence,
}

/// Type-erased deferred observation handle passed into
/// `WorthQueryApplicationQueryPublicationReceipt` without extra allocation.
pub trait DeferredStandingObservation: Send + Sync {
    fn observation(&self) -> Option<WorthQueryApplicationQueryObservation>;
}

pub(crate) struct MaterializedStandingDisclosure<Query> {
    pub observed_sources: Vec<WorthQueryObservedSource<Query>>,
    pub result_set_observation: WorthQueryObservedResultSet<Query>,
    pub request_affinity: WorthQueryApplicationQueryRequestAffinity,
    pub receipt: WorthQueryApplicationQueryAccessReceipt,
    pub observation: WorthQueryApplicationQueryObservation,
}

pub struct StandingPointReadDeferred<Query> {
    pub(super) entry: Arc<StandingPointReadEntry>,
    pub(super) registry: WorthQueryObservedSourceMeaningRegistry,
    pub(super) runtime_authority: u64,
    pub(super) runtime_instance_id: u64,
    pub(super) entity_id: EntityId,
    pub(super) snapshot_id: SnapshotId,
    pub(super) basis_version: VersionId,
    pub(super) basis_descriptor: Arc<RelationalBranchBasisDescriptor>,
    pub(super) product_selection: Arc<WorthQueryProductBranchReadIdentity>,
    pub(super) lookup_generation: DerivedIndexGenerationId,
    pub(super) lookup_examined: usize,
    pub(super) encoded_scope: AspectValue,
    pub(super) field_revisions: SmallFieldRevisions,
    pub(super) projected_field_count: usize,
    pub(super) valid_until: Instant,
    pub(super) request_scope: WorthQueryRequestScope,
    pub(super) original_producer: Option<Arc<OriginalSettledProducerObservation>>,
    materialized: OnceLock<Box<MaterializedStandingDisclosure<Query>>>,
    _marker: PhantomData<fn() -> Query>,
}

impl<Query> StandingPointReadDeferred<Query> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        entry: Arc<StandingPointReadEntry>,
        registry: WorthQueryObservedSourceMeaningRegistry,
        runtime_authority: u64,
        runtime_instance_id: u64,
        entity_id: EntityId,
        snapshot_id: SnapshotId,
        basis_version: VersionId,
        basis_descriptor: Arc<RelationalBranchBasisDescriptor>,
        product_selection: Arc<WorthQueryProductBranchReadIdentity>,
        lookup_generation: DerivedIndexGenerationId,
        lookup_examined: usize,
        encoded_scope: AspectValue,
        field_revisions: SmallFieldRevisions,
        projected_field_count: usize,
        valid_until: Instant,
        request_scope: WorthQueryRequestScope,
        original_producer: Option<Arc<OriginalSettledProducerObservation>>,
    ) -> Self {
        Self {
            entry,
            registry,
            runtime_authority,
            runtime_instance_id,
            entity_id,
            snapshot_id,
            basis_version,
            basis_descriptor,
            product_selection,
            lookup_generation,
            lookup_examined,
            encoded_scope,
            field_revisions,
            projected_field_count,
            valid_until,
            request_scope,
            original_producer,
            materialized: OnceLock::new(),
            _marker: PhantomData,
        }
    }

    pub fn summary(&self) -> StandingPointReadReceiptSummary {
        StandingPointReadReceiptSummary {
            query_identity: self.entry.plan.query_identity.clone(),
            parameter_binding_identity: self.entry.plan.parameter_binding_identity,
            runtime_instance_id: self.runtime_instance_id,
            branch_name: Arc::clone(&self.entry.plan.branch_name_arc),
            snapshot_id: self.snapshot_id.0,
            basis_version: self.basis_version.as_u64(),
            projected_field_count: self.projected_field_count,
            publication_canonical_work: self.entry.plan.canonical_work.publication(),
        }
    }

    pub(crate) fn materialize(&self) -> &MaterializedStandingDisclosure<Query> {
        self.materialized
            .get_or_init(|| Box::new(materialize::build_materialized(self)))
    }
}

impl<Query: 'static> DeferredStandingObservation for StandingPointReadDeferred<Query> {
    fn observation(&self) -> Option<WorthQueryApplicationQueryObservation> {
        Some(self.materialize().observation.clone())
    }
}
