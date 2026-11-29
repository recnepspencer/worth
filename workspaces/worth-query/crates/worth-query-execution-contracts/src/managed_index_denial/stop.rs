//! Actual request and storage causes remain distinct from pure provider refusals.
use worth_execution::{ExecutionRequestArrayDenial, WorkCeilingDenial};

/// Why controlled index work stopped before producing a usable answer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryManagedIndexStop {
    Projection(crate::projection_denial::WorthQueryApplicationProjectionDenial),
    Content(worth_relational::facade::content::RelationalContentDenial),
    Coverage(worth_proof::ManagedIndexCoverageDenial),
    ForeignCoverage,
    IncompleteCoverage,
    MembershipUnavailable,
    RefinementUnavailable,
    IncompleteRefinement,
    IncompleteTraversal,
    SummaryUnavailable,
    SummaryMismatch,
    ForeignSummarySource,
    Request(WorkCeilingDenial),
    Storage(ExecutionRequestArrayDenial),
    /// Original allocation/request refusal while retaining persistent Source material.
    MaterialStorage(worth_relational::facade::transactions::RelationalExecutionDenialCause),
    ValueDecode(
        worth_query_execution_foundation::facade::primary_graph::value_decode::WorthQueryValueDecodeDenial,
    ),
    ForeignNode,
    UnwrittenNode,
    NodeCapacityExceeded,
    InvalidRoot,
    ForeignSourceSlot,
    SourceSlotUnavailable,
    CapacityOverflow,
    IncrementalUnavailable,
    SourceStructureUnavailable,
    SourceStructureIncomplete,
    DuplicateSourceSlot,
    DuplicateNodeParent,
    SourceStructureCycle,
    OrderedStorage(worth_execution::ExecutionOrderedMapDenial),
    NativeSource(worth_relational::facade::runtime::StructuralWalkDenialKind),
}

/// A provider's original typed refusal, or an original controlled-work stop.
#[derive(Debug)]
pub enum WorthQueryManagedIndexProviderStop<Domain> {
    Controlled(WorthQueryManagedIndexStop),
    Domain(Domain),
}

impl<D> From<WorthQueryManagedIndexStop> for WorthQueryManagedIndexProviderStop<D> {
    fn from(cause: WorthQueryManagedIndexStop) -> Self {
        Self::Controlled(cause)
    }
}

impl From<worth_execution::ExecutionOrderedMapDenial> for WorthQueryManagedIndexStop {
    fn from(cause: worth_execution::ExecutionOrderedMapDenial) -> Self {
        match cause {
            worth_execution::ExecutionOrderedMapDenial::Request(cause) => Self::Request(cause),
            worth_execution::ExecutionOrderedMapDenial::CapacityOverflow => Self::CapacityOverflow,
            cause => Self::OrderedStorage(cause),
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryManagedIndexStop, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Projection(cause) => description!(
            "query.contracts.managed_index.projection",
            from cause,
            "Managed index: projection.",
        ),
        Self::Content(..) => description!("query.contracts.managed_index.content", InvalidInput, "Managed index: content."),
        Self::Coverage(..) => description!(
            "query.contracts.managed_index.coverage",
            InvalidInput,
            "Managed index: coverage.",
        ),
        Self::ForeignCoverage => description!(
            "query.contracts.managed_index.foreign_coverage",
            Conflict,
            "Managed index: foreign coverage.",
        ),
        Self::IncompleteCoverage => description!(
            "query.contracts.managed_index.incomplete_coverage",
            InvalidInput,
            "Managed index: incomplete coverage.",
        ),
        Self::MembershipUnavailable => description!(
            "query.contracts.managed_index.membership_unavailable",
            Unavailable,
            "Managed index: membership unavailable.",
        ),
        Self::RefinementUnavailable => description!(
            "query.contracts.managed_index.refinement_unavailable",
            Unavailable,
            "Managed index: refinement unavailable.",
        ),
        Self::IncompleteRefinement => description!(
            "query.contracts.managed_index.incomplete_refinement",
            InvalidInput,
            "Managed index: incomplete refinement.",
        ),
        Self::IncompleteTraversal => description!(
            "query.contracts.managed_index.incomplete_traversal",
            InvalidInput,
            "Managed index: incomplete traversal.",
        ),
        Self::SummaryUnavailable => description!(
            "query.contracts.managed_index.summary_unavailable",
            Unavailable,
            "Managed index: summary unavailable.",
        ),
        Self::SummaryMismatch => description!(
            "query.contracts.managed_index.summary_mismatch",
            Conflict,
            "Managed index: summary mismatch.",
        ),
        Self::ForeignSummarySource => description!(
            "query.contracts.managed_index.foreign_summary_source",
            Conflict,
            "Managed index: foreign summary source.",
        ),
        Self::Request(cause) => description!(
            "query.contracts.managed_index.request",
            from cause,
            "Managed index: request.",
        ),
        Self::Storage(..) => description!("query.contracts.managed_index.storage", Unavailable, "Managed index: storage."),
        Self::MaterialStorage(..) => description!(
            "query.contracts.managed_index.material_storage",
            Unavailable,
            "Managed index: material storage.",
        ),
        Self::ValueDecode(..) => description!(
            "query.contracts.managed_index.value_decode",
            InvalidInput,
            "Managed index: value decode.",
        ),
        Self::ForeignNode => description!(
            "query.contracts.managed_index.foreign_node",
            Conflict,
            "Managed index: foreign node.",
        ),
        Self::UnwrittenNode => description!(
            "query.contracts.managed_index.unwritten_node",
            InvalidInput,
            "Managed index: unwritten node.",
        ),
        Self::NodeCapacityExceeded => description!(
            "query.contracts.managed_index.node_capacity_exceeded",
            Exhausted,
            "Managed index: node capacity exceeded.",
        ),
        Self::InvalidRoot => description!(
            "query.contracts.managed_index.invalid_root",
            InvalidInput,
            "Managed index: invalid root.",
        ),
        Self::ForeignSourceSlot => description!(
            "query.contracts.managed_index.foreign_source_slot",
            Conflict,
            "Managed index: foreign source slot.",
        ),
        Self::SourceSlotUnavailable => description!(
            "query.contracts.managed_index.source_slot_unavailable",
            Unavailable,
            "Managed index: source slot unavailable.",
        ),
        Self::CapacityOverflow => description!(
            "query.contracts.managed_index.capacity_overflow",
            Exhausted,
            "Managed index: capacity overflow.",
        ),
        Self::IncrementalUnavailable => description!(
            "query.contracts.managed_index.incremental_unavailable",
            Unavailable,
            "Managed index: incremental unavailable.",
        ),
        Self::SourceStructureUnavailable => description!(
            "query.contracts.managed_index.source_structure_unavailable",
            Unavailable,
            "Managed index: source structure unavailable.",
        ),
        Self::SourceStructureIncomplete => description!(
            "query.contracts.managed_index.source_structure_incomplete",
            InvalidInput,
            "Managed index: source structure incomplete.",
        ),
        Self::DuplicateSourceSlot => description!(
            "query.contracts.managed_index.duplicate_source_slot",
            InvalidInput,
            "Managed index: duplicate source slot.",
        ),
        Self::DuplicateNodeParent => description!(
            "query.contracts.managed_index.duplicate_node_parent",
            InvalidInput,
            "Managed index: duplicate node parent.",
        ),
        Self::SourceStructureCycle => description!(
            "query.contracts.managed_index.source_structure_cycle",
            InvalidInput,
            "Managed index: source structure cycle.",
        ),
        Self::OrderedStorage(..) => description!(
            "query.contracts.managed_index.ordered_storage",
            Unavailable,
            "Managed index: ordered storage.",
        ),
        Self::NativeSource(..) => description!(
            "query.contracts.managed_index.native_source",
            InvalidInput,
            "Managed index: native source.",
        ),
    }
});

impl std::error::Error for WorthQueryManagedIndexStop {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::MaterialStorage(cause) => Some(cause),
            Self::Projection(cause) => Some(cause),
            Self::Content(cause) => Some(cause),
            Self::Request(cause) => Some(cause),
            Self::Coverage(..)
            | Self::ForeignCoverage
            | Self::IncompleteCoverage
            | Self::MembershipUnavailable
            | Self::RefinementUnavailable
            | Self::IncompleteRefinement
            | Self::IncompleteTraversal
            | Self::SummaryUnavailable
            | Self::SummaryMismatch
            | Self::ForeignSummarySource
            | Self::Storage(..)
            | Self::ValueDecode(..)
            | Self::ForeignNode
            | Self::UnwrittenNode
            | Self::NodeCapacityExceeded
            | Self::InvalidRoot
            | Self::ForeignSourceSlot
            | Self::SourceSlotUnavailable
            | Self::CapacityOverflow
            | Self::IncrementalUnavailable
            | Self::SourceStructureUnavailable
            | Self::SourceStructureIncomplete
            | Self::DuplicateSourceSlot
            | Self::DuplicateNodeParent
            | Self::SourceStructureCycle
            | Self::OrderedStorage(..)
            | Self::NativeSource(..) => None,
        }
    }
}

worth_query_admission::query_denial_report!(impl [Domain: std::error::Error + Send + Sync + 'static] WorthQueryManagedIndexProviderStop<Domain>, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Controlled(cause) => description!(
            "query.contracts.managed_index_provider.controlled",
            from cause,
            "Managed index provider: controlled.",
        ),
        Self::Domain(..) => description!(
            "query.contracts.managed_index_provider.domain",
            InvalidInput,
            "Managed index provider: domain.",
        ),
    }
});

impl<Domain: std::error::Error + Send + Sync + 'static> std::error::Error
    for WorthQueryManagedIndexProviderStop<Domain>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Controlled(cause) => Some(cause),
            Self::Domain(cause) => Some(cause),
        }
    }
}
