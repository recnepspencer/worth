//! Installed domain rules and bounded committed and proposed-state access.
//!
//! An ordinary rule can declare `managed_index_read` and retain a managed index
//! for an observed scope entity with
//! [`WorthQueryApplicationInvariantScopePlanner::retain_managed_index_at`].
//! Rules declared with `managed_index_source` receive one invocation per
//! affected Source scope and use `retain_managed_index` within each invocation.

/// Refuse with an application's structured code and message: declare
/// `type Refusal = WorthQueryDomainRefusal; type RefusalBinding = WorthQueryDomainRefusalBinding;`.
pub use super::domain_refusal::{WorthQueryDomainRefusal, WorthQueryDomainRefusalBinding};
pub use crate::domain_computation::primary_graph::application_invariant::{
    CustomInvariantInterruption, CustomInvariantNameReadDenial, WorthQueryAggregateIdentity,
    WorthQueryApplicationInvariantComponent, WorthQueryApplicationInvariantComponentSetBinding,
    WorthQueryApplicationInvariantComponents, WorthQueryApplicationInvariantContext,
    WorthQueryApplicationInvariantDerivedMemberRelation,
    WorthQueryApplicationInvariantDerivedOrbit, WorthQueryApplicationInvariantDerivedRelation,
    WorthQueryApplicationInvariantDerivedRelationBinding,
    WorthQueryApplicationInvariantDerivedWalk, WorthQueryApplicationInvariantDerivedWalkStep,
    WorthQueryApplicationInvariantEntity, WorthQueryApplicationInvariantEntityBinding,
    WorthQueryApplicationInvariantError, WorthQueryApplicationInvariantFieldBinding,
    WorthQueryApplicationInvariantGraphComponent, WorthQueryApplicationInvariantGraphComponents,
    WorthQueryApplicationInvariantGraphMember, WorthQueryApplicationInvariantIncomingSumBinding,
    WorthQueryApplicationInvariantManagedIndexBinding, WorthQueryApplicationInvariantOrbit,
    WorthQueryApplicationInvariantProjectedCaseBinding,
    WorthQueryApplicationInvariantProjectedDomainBinding, WorthQueryApplicationInvariantReadView,
    WorthQueryApplicationInvariantRelation, WorthQueryApplicationInvariantRelationBinding,
    WorthQueryApplicationInvariantRule, WorthQueryApplicationInvariantScopePlanner,
    WorthQueryApplicationInvariantVerdict, WorthQueryApplicationInvariantWalk,
    WorthQueryApplicationInvariantWalkIter, WorthQueryApplicationInvariantWalkStep,
    WorthQueryEmptyInvariantRefusal, WorthQueryInvariantAccessDenial,
    WorthQueryInvariantAccessDenialKind, WorthQueryInvariantDerivedChanges,
    WorthQueryInvariantFragment, WorthQueryInvariantManagedIndexPair,
    WorthQueryInvariantManagedIndexRead, WorthQueryInvariantNameDenial,
    WorthQueryInvariantRefusalDecodeDenial, WorthQueryPreparedInvariantDerivedChanges,
    WorthQueryPreparedInvariantManagedIndex,
};
pub use crate::domain_computation::primary_graph::{
    WorthQueryApplicationInvariantFactories, WorthQueryApplicationInvariantSchemaResolver,
    WorthQueryInvariantComponentSetBindingDenial,
};
pub use crate::domain_computation::primary_graph::{
    WorthQueryInvariantProjectionWork, WorthQueryManagedIndexInvariantDenial,
};
pub use crate::domain_computation::provider_session::decode_invariant_fields;
/// What `summarize_exclusive_incoming` answers, in an operation or an invariant.
pub use crate::facade::primary_graph::WorthQueryInvariantAggregate;
pub use worth_foundational::facade::AspectValue;
/// Original cascade policy carried by endpoint-deletion refusals.
pub use worth_relational::facade::config::CascadeDeletePolicy;
/// Native kind identity carried as law-refusal diagnostics, without graph authority.
pub use worth_relational::facade::identity::KindId;
pub use worth_relational::facade::identity::{EntityId, RelationId};
/// Original native contract identity and law parameters carried by typed refusals.
pub use worth_relational::facade::schema::{
    ContractId, EndpointDeletionIntegrityMode, SymmetryMode, UniquenessScope,
};
/// Original proposed or committed endpoints carried by relation-law denials.
pub use worth_relational::facade::transactions::{EntityReference, RelationCardinalityBoundary};

/// How the commit an installed rule judges holds its records, as its committer declared.
pub use worth_relational::facade::mvcc::RelationalCommitOrigin;
/// Relational owns the cooperative budget supplied to installed application rules.
pub use worth_relational::facade::runtime::CustomInvariantLeaseBudget;

/// Original allocation refusal context carried by invariant read denials.
pub use worth_execution::{MemoryLimitDenial, MemoryLimitLevel};
/// Direction of traversal relative to a stored relation's source and target.
pub use worth_foundational::facade::RelationDirection;

// Typed immutable content shared by the public reader doors.
pub use crate::domain_computation::primary_graph::{AdmittedContent, ContentReadDenial};

pub use crate::domain_computation::primary_graph::invariant_projection::{
    WorthQueryInvariantProjectionWalk, WorthQueryRelationWalkLimit, WorthQueryRelationWalkLimits,
};

pub use worth_query_execution_contracts::facade::{
    WorthQueryInvariantProjectionTraversalDenial, WorthQueryInvariantProjectionTraversalDenialKind,
};

/// Projections over every branch of a Home and their head-move invariants.
pub use crate::domain_computation::primary_graph::home_cross_branch::WorthQueryCrossBranchInstallDenial;
pub use worth_query_execution_query::facade::primary_graph::cross_branch::{
    CrossBranchCommitRule, CrossBranchInvariants, CrossBranchJournalCheck, CrossBranchKeyResult,
    WorthQueryCrossBranchProjection,
};
