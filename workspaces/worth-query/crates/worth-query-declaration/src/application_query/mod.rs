mod authorization_requirement;
mod basis_support;
mod binding;
mod canonical_basis;
mod component_selection;
pub use component_selection::{
    ApplicationQueryComponentMeaning, ApplicationQueryComponentRef,
    ApplicationQueryComponentSelection, WorthQueryPortableApplicationQueryComponentParts,
};
mod continuation;
mod definition;
mod dependency_equivalence;
mod derived_view;
mod disclosure_contract;
mod erased_definition;
mod expression_snapshot;
mod history;
mod inspection;
mod lane_eligibility;
mod live_cause;
mod managed_index;
pub use managed_index::{
    ApplicationManagedIndexMatchPosture, ApplicationManagedIndexRefinement,
    ApplicationManagedIndexRefinementMeaning, WorthQueryPortableManagedIndexRefinementParts,
};
mod marker_identity;
pub use managed_index::{
    ApplicationInvariantManagedIndexSource, ApplicationManagedIndexBinding,
    ApplicationManagedIndexBindingDescriptor, ApplicationManagedIndexColdSource,
    ApplicationManagedIndexDefinition, ApplicationManagedIndexDefinitionDenial,
    ApplicationManagedIndexMaintenance, ApplicationManagedIndexMembership,
    ApplicationManagedIndexProbeMeaning, ApplicationManagedIndexQueryIntent,
    ApplicationManagedIndexRef, ApplicationManagedIndexSelectionRecipe,
    ApplicationManagedIndexSourceMeaning, ApplicationManagedIndexSourceParameters,
    ApplicationManagedIndexSourceScope, ApplicationManagedIndexSourceStructure,
    ApplicationQueryManagedIndexMeaning, ErasedApplicationManagedIndexDefinition,
    WorthQueryPortableManagedIndexParts, WorthQueryPortableManagedIndexProbeParts,
    WorthQueryPortableQueryManagedIndexParts,
};
mod orbit;
mod ordering;
pub use orbit::{
    ApplicationQueryOrbitMeaning, ApplicationQueryOrbitRef,
    WorthQueryPortableApplicationQueryOrbitParts,
};
mod one_of;
mod optional_aspect_field;
mod parameters;
mod reference;
mod related_predicate;
mod result_field_presence;
mod result_field_selector;
pub use one_of::{
    one_of_case_name, ApplicationQueryOneOfRef, OneOfCaseName, OneOfCaseSelection, OneOfGroupKind,
    OptionalOneOf, RequiredOneOf,
};
pub use optional_aspect_field::ApplicationQueryOptionalAspectFieldRef;
pub use result_field_presence::ApplicationQueryResultFieldPresence;
mod result_relation_selector;
mod result_shape;
mod result_slot_key;
mod result_traversal;
mod root_selection;
mod validation;
mod where_filter;

pub use crate::application_schema::application_query_authoring::{
    ApplicationQueryRegistration, RegisteredQueryDefinition,
};
pub use authorization_requirement::ApplicationQueryAuthorizationRequirement;
pub use basis_support::ApplicationQueryBasisSupport;
pub use binding::{
    ApplicationLiveQueryIntent, ApplicationQueryBinding, ApplicationQueryBindingDescriptor,
    ApplicationQueryBindingLimits, ApplicationQueryBindingReference,
    ApplicationQueryBindingReferenceParts, ApplicationQueryFieldScope,
    ApplicationQueryInputPreparationDenial, ApplicationQueryIntent,
    ApplicationQueryPrincipalBindingContract, ApplicationQueryPrincipalScope,
    ApplicationQueryScopeBinding, ApplicationQueryScopeContract, ApplicationQueryScopeResolution,
    ApplicationQueryScopeResolutionMode,
};
pub use canonical_basis::ApplicationQueryCanonicalArtifact;
pub use continuation::{
    ApplicationQueryContinuationTarget, WorthQueryPortableApplicationQueryContinuationParts,
};
pub use definition::{
    ApplicationQueryAuthorizationAuthoring, ApplicationQueryBasisAuthoring,
    ApplicationQueryCardinality, ApplicationQueryCardinalityAuthoring, ApplicationQueryDefinition,
    ApplicationQueryDefinitionBuilder, ApplicationQueryDisclosureAuthoring,
    ApplicationQueryLaneAuthoring, ApplicationQueryPredicate, ApplicationQueryPredicateExpected,
    ApplicationQueryResultAuthoring, ApplicationQueryRootAuthoring, ApplicationQueryScopeAuthoring,
};
pub use dependency_equivalence::ApplicationQueryDependencyEquivalence;
pub use derived_view::{ApplicationDerivedViewDefinition, ApplicationDerivedViewLimits};
pub use disclosure_contract::{
    ApplicationDisclosureClassification, ApplicationHistoryMetadataDisclosureDenial,
    ApplicationQueryDisclosureContract, ApplicationQueryDisclosurePosture,
    ApplicationQueryDisclosureRule, ApplicationQueryDisclosureSelector,
    ApplicationQueryInfluenceContract, ApplicationQueryObservableInfluence,
    WorthQueryPortableApplicationQueryDisclosureParts,
};
pub use erased_definition::{
    ErasedApplicationQueryDefinition, WorthQueryPortableApplicationQueryParts,
};
pub use expression_snapshot::ApplicationQueryExpressionSnapshot;
pub use history::{
    ApplicationHistoryAspectSelection, ApplicationHistoryMetadataFacet,
    ApplicationHistoryMetadataMeaning, ApplicationHistoryMetadataRef,
    ApplicationHistoryQueryBinding, ApplicationHistoryQueryDefinition,
    ApplicationHistoryQueryDefinitionBuilder, ApplicationHistoryQueryDefinitionDenial,
    ApplicationHistoryTarget, ErasedApplicationHistoryQueryDefinition, HistoryRefValue,
    InvalidHistoryRefValue, WorthQueryPortableApplicationHistoryQueryParts,
};
pub use inspection::{
    ApplicationQueryInspectionDefinition, ApplicationQueryInspectionDefinitionDenial,
    ApplicationQueryInspectionMetadataFacet, ApplicationQueryInspectionMetadataMeaning,
    ApplicationQueryInspectionMetadataRef, ErasedApplicationQueryInspectionDefinition,
    WorthQueryPortableApplicationQueryInspectionParts,
};
pub use lane_eligibility::ApplicationQueryLaneEligibility;
pub use live_cause::{
    ApplicationQueryLiveCauseBinding, ApplicationQueryLiveCauseContract,
    ApplicationQueryLiveInvalidationMode, ApplicationQueryLiveTargetMode,
    WorthQueryPortableApplicationQueryLiveCauseParts,
};
pub use marker_identity::ApplicationQueryMarkerIdentity;
pub use ordering::{
    ApplicationQueryOrderingDirection, ApplicationQueryOrderingTerm,
    WorthQueryPortableApplicationQueryOrderingParts,
};
pub use parameters::{
    ApplicationQueryParameterDefinition, ApplicationQueryParameterRef,
    ApplicationQueryParameterSet, ApplicationQueryParameterValue, ApplicationQueryParameters,
};
pub use reference::ApplicationQueryReference;
pub use related_predicate::{
    validate_related_predicates, ApplicationQueryRelatedPolarity, ApplicationQueryRelatedPredicate,
    ApplicationQueryRelatedPredicateMeaning, ApplicationQueryRelatedTargetPredicate,
    WorthQueryPortableApplicationQueryRelatedPredicateParts,
};
pub use result_field_selector::{
    ApplicationQueryOptionalResultFieldRef, ApplicationQueryResultFieldRef,
};
pub use result_relation_selector::{
    ApplicationQueryResultRelationCardinality, ApplicationQueryResultRelationRef, ExactlyOneResult,
    ManyResults, OptionalOneResult,
};
pub use result_shape::{
    ApplicationQueryExpressionContextDenial, ApplicationQueryRelationPredicate,
    ApplicationQueryResultField, ApplicationQueryResultRelation, ApplicationQueryResultShape,
    ApplicationQueryResultShapeBuilder, TypedApplicationQueryResultShape,
    WorthQueryPortableApplicationQueryResultFieldParts,
    WorthQueryPortableApplicationQueryResultRelationParts,
    WorthQueryPortableApplicationQueryResultShapeParts,
};
pub use result_slot_key::ApplicationQueryResultSlotKey;
pub use result_traversal::{
    ApplicationQueryResultTraversal, ApplicationQueryResultTraversalDirection,
    ApplicationQueryResultTraversalEndpoints, ForwardResultTraversal, ReverseResultTraversal,
};
pub use root_selection::{
    ApplicationQueryRootPath, ApplicationQueryRootPathGuard, ApplicationQueryRootPathMeaning,
    ApplicationQueryRootPathSourceKind, ApplicationQueryRootPathStep,
    ApplicationQueryRootPathTraversal, RelationDirection,
    WorthQueryPortableApplicationQueryRootPathGuardParts,
    WorthQueryPortableApplicationQueryRootPathParts,
};
pub use validation::ApplicationQueryDefinitionDenial;
pub(crate) use validation::{
    predicate_literal_is_valid, validate_portable_application_query_freshly,
};
pub use where_filter::{
    ApplicationQueryComparisonOp, ApplicationQueryWhereFilter, ApplicationQueryWhereFilterClauses,
    ApplicationQueryWhereFilterDenial, ApplicationQueryWhereFilterOperand,
    ApplicationQueryWhereFilterOperands, ApplicationQueryWhereFilterProgram,
    ApplicationQueryWhereFilterSource, FilterExpr,
};

#[cfg(test)]
mod live_whole_result_tests;
#[cfg(test)]
mod parameter_dimensions_tests;
