//! Authored static application composition.
pub use worth_foundational::facade::CanonicalDigestWorkBudget;

mod action;
mod adoption_authorization;
pub use adoption_authorization::{
    ApplicationProgramAdoptionAuthorizationDeclaration,
    ApplicationProgramAdoptionAuthorizationVisitor, ApplicationProgramAdoptionBinding,
    ApplicationProgramAdoptionContext,
};
mod action_correspondence;
mod change_shape;
mod connection;
mod coupled_output;
mod derived_artifact;
mod derived_collection;
mod evaluated_requirement;
mod evolution;
mod external_input;
mod feature;
mod feature_dependency;
mod identity;
mod instance;
mod locality;
mod managed_computation;
mod manifest;
mod operation_body_encoding;
mod output_graph;
mod required_output;
pub(crate) use coupled_output::DescribeCoupledOutputs;
pub use coupled_output::{ApplicationCoupledOutputVisitor, DeclaredCoupledOutputConnection};
pub use required_output::{
    WorthQueryApplicationOutputDemand, WorthQueryApplicationRequiredOutputConnection,
    WorthQueryApplicationRequiredOutputSource, WorthQueryProducerApplicability,
    WorthQueryProducerLifecyclePosture, WorthQueryProducerOutputFamily,
    WorthQueryRequiredOutputConnectionDenial,
};
mod output_posture;
mod program;
mod program_outputs;
mod rule;
mod semantic_encoding;
mod workflow;

#[cfg(test)]
mod program_tests;

pub use action::{
    ApplicationAction, ApplicationActionDelivery, ApplicationActionDeliveryMode,
    ApplicationActionOutputRoots, ApplicationActionSpecBuilder,
    ApplicationDiscoveredActionDelivery, ApplicationDiscoveredBatchDelivery,
    ApplicationDiscoveredDeliveryMode, ApplicationDiscoveredQueryDelivery,
    ApplicationFixedDeliveryMode, ApplicationOutputActionDeliveryDeclaration,
    ApplicationRetainedCommit, ApplicationSourceCompletion,
};
pub use action::{
    ApplicationActionCorrespondenceDeclaration, ApplicationActionDeclaration,
    ApplicationActionDeliveryDeclaration, ApplicationActionReference, ApplicationActionSelector,
    ApplicationFixedActionDelivery, ApplicationFixedBatchDelivery, ApplicationFixedQueryDelivery,
    ApplicationNoProjection, ApplicationOutputProjection, ApplicationQueryBatchProjection,
    ApplicationQueryProjection,
};
pub use action_correspondence::{
    ApplicationOptionalMemberEdit, ApplicationRepeatedOptionalMemberCorrespondence,
};
pub use change_shape::{
    ApplicationChangePosture, ApplicationChangeShape, ApplicationChangeShapeDeclaration,
};
pub use connection::{
    ApplicationConnectionDeclaration, ApplicationConnectionIdentity,
    ApplicationConnectionInstanceRef, ApplicationConnectionRef,
    ApplicationOccurrenceConnectionBinding,
};
pub use derived_artifact::{
    ApplicationArtifactDependency, ApplicationArtifactRetention, ApplicationArtifactSuccession,
    ApplicationDerivedArtifact, ApplicationDerivedArtifactDeclaration,
    ApplicationDerivedArtifactGovernance,
};
pub use derived_collection::{
    ApplicationCollectionCompleteness, ApplicationCollectionContributor,
    ApplicationCollectionGrouping, ApplicationCollectionIncompletePosture,
    ApplicationCollectionLineage, ApplicationCollectionMeasures, ApplicationDerivedCollection,
    ApplicationDerivedCollectionDeclaration,
};
pub use evaluated_requirement::{
    ApplicationEvaluatedRequirement, ApplicationEvaluatedRequirementRule,
    ApplicationRequirementSubmissionDenial,
};
pub(in crate::application_program) use evolution::ApplicationProgramRevisionBudgetDenial;
pub use evolution::{
    operation_semantic_owner, ApplicationProgramMigrationAssessmentRequirement,
    ApplicationProgramRevision, ApplicationSemanticChange, ApplicationSemanticChangeKind,
    ApplicationSemanticDescription, ApplicationSemanticDiff, ApplicationSemanticDiffDenial,
    ApplicationSemanticFact, ApplicationSemanticFamily,
};
pub use external_input::{ApplicationExternalInputProvider, ApplicationExternalInputResolution};
pub use feature::{
    ApplicationFeature, ApplicationFeatureDeclaration, ApplicationFeatureDefinition,
    ApplicationFeatureInputDeclaration, ApplicationFeatureInputLeaf, ApplicationFeatureInputList,
    ApplicationFeatureInputsShape, ApplicationFeatureOutputDeclaration, ApplicationFeatureSpec,
    ApplicationFeatureSpecBuilder, ApplicationInputPort, ApplicationOutputPort, ApplicationPortRef,
    ApplicationRequiredFeatureOutput, ApplicationRequiredFeatureRoleDeclaration,
    ApplicationRequiredFeatureRoleKind, ApplicationRequiredFeatureRoles,
};
pub use feature_dependency::{FeatureDependsOn, FeatureKeyValue};
pub use identity::ApplicationProgramIdentity;
pub use instance::{ApplicationCompositionInstance, ApplicationRootComposition};
pub use locality::{
    ApplicationLocalityDeclaration, ApplicationLocalityGranule, ApplicationLocalityScope,
};
pub use managed_computation::{
    ApplicationComputationExecution, ApplicationComputationInput, ApplicationComputationMode,
    ApplicationComputationPartition, ApplicationComputationReuse, ApplicationComputationStopped,
    ApplicationDerivedRelationCountPartition, ApplicationManagedComputation,
    ApplicationManagedComputationDeclaration, ApplicationSingleComputationPartition,
    PartitionedComputation, SerialComputation,
};
pub use manifest::ApplicationProgramManifest;
pub use output_graph::{
    ApplicationCapturedInputConnection, ApplicationCapturedPrerequisites,
    ApplicationConnectionShape, ApplicationDemandOutputGraph, ApplicationDiscoveredOutputGraph,
    ApplicationDiscoveredOutputRoot, ApplicationFixedOutputRoot, ApplicationOccurrenceComponent,
    ApplicationOccurrenceConnections, ApplicationOccurrenceGroup, ApplicationOutputChildrenShape,
    ApplicationOutputEdge, ApplicationOutputEdgeShape, ApplicationOutputEdgesShape,
    ApplicationOutputGraph, ApplicationOutputGraphShape, ApplicationOutputLeaf,
    ApplicationOutputOccurrences, ApplicationPrerequisiteSource, ApplicationRequiredOutputRoot,
    ApplicationStoredPrerequisites, WorthQueryProducerInputCaptureDefinition,
};
pub use output_posture::{ApplicationNoOutputGraph, ApplicationProgramOutputShape};
pub use program::{
    ApplicationProgramAuthoring, ApplicationProgramConnectionOrder, ApplicationProgramDefinition,
    ApplicationProgramValidationDenial, ApplicationProgramValidationDenialKind,
    ValidatedApplicationProgram,
};
pub use program_outputs::{
    ApplicationActionOutput, ApplicationFeatureOutputMembers, ApplicationFeatureOutputs,
    ApplicationProgramOutputRootsShape, ApplicationProgramOutputs, ApplicationProgramOutputsShape,
};
pub use rule::{
    ApplicationCommitBoundary, ApplicationLocalRuleInstanceRef, ApplicationLocalRuleRef,
    ApplicationMutationSensitive, ApplicationProgramRuleDeclaration, ApplicationProgramRulesShape,
    ApplicationRuleAt, ApplicationRuleLeaf, ApplicationRuleList, ApplicationSharedRuleInstanceRef,
    ApplicationSharedRuleRef, ApplicationSnapshotPublication,
};
pub use workflow::*;
/// The determinism contract a managed computation declares, the identity of
/// the installed equivalence predicate such a contract may name, and the
/// identity a computation partition key derives.
pub use worth_foundational::facade::{
    DeterminismContract, EquivalenceContractId, PartitionIdentity,
};
