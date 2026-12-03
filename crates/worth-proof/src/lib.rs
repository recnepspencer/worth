//! Compile-time proof-bearing progression substrate for WORTH.

mod application_publication;
mod artifact;
mod assumption;
mod band;
mod binding;
mod brand;
mod collections;
mod composite_signal_publication;
mod composition;
pub use composite_signal_publication::{
    AdmittedCompositeSignalPublication, CompositeSignalPublicationAdmissionDenial,
    InstalledCompositeSignalPublicationAuthority, InstalledCompositeSignalPublicationOwner,
};
pub mod contracts;
mod durable_publication;
mod proven_no_effect_publication;
pub use proven_no_effect_publication::ProvenNoEffectPublication;
mod signal_branch_readmission;
pub use signal_branch_readmission::SignalBranchReadmitted;
mod signal_owner_readmission;
pub use signal_owner_readmission::SignalOwnerReadmitted;
mod dx;
mod effect;
mod home_binding;
mod home_query_corrections;
pub use home_query_corrections::{
    AdmittedHomeQueryCorrections, CommittedHomeQueryCorrection, HomeQueryCorrectionSubject,
    HomeQueryCorrectionsAuthority, HomeQueryCorrectionsOwner, NoEffectHomeQueryCorrection,
};
mod home_query_dispatch;
pub use home_query_dispatch::{
    AdmittedHomeQueryDispatch, CommittedHomeQueryDispatch, HomeQueryDispatchAuthority,
    HomeQueryDispatchOwner, HomeQueryDispatchSubject, NoEffectHomeQueryDispatch,
    QueryDispatchCloseCustody,
};
mod home_query_obligations;
pub use home_query_obligations::{
    AdmittedHomeQueryObligations, CommittedHomeQueryObligation, HomeQueryObligationSubject,
    HomeQueryObligationsAuthority, HomeQueryObligationsOwner, NoEffectHomeQueryObligation,
};
mod workflow_ending_actor;
pub use workflow_ending_actor::AdmittedWorkflowEndingActor;
mod home_incarnation;
pub use home_incarnation::{HomeIncarnationDenial, HomeIncarnationFence};
mod home_program_transition;
pub use home_program_transition::{
    AdmittedHomeProgramTransitionCatalog, AdmittedHomeProgramTransitionExecution,
    AdmittedHomeProgramTransitionPlan, AdmittedHomeProgramTransitionPlanningRequest,
    AdmittedHomeProgramTransitionStep, AdmittedHomeProgramTransitionSuccessor,
    CompletedHomeProgramTransitionSteps, HomeProgramTransitionAdmissionDenial,
    HomeProgramTransitionAuthority, HomeProgramTransitionBindingCommitted,
    HomeProgramTransitionOwner, HomeProgramTransitionRequired,
};
mod home_world_selection;
pub use home_world_selection::{
    AdmittedHomeWorldSelection, CompletedHomeWorldSelection, HomeWorldSelectionAdmissionDenial,
    HomeWorldSelectionAuthority, HomeWorldSelectionCompletionOwner, HomeWorldSelectionOwner,
    VerifiedHomeWorldSelection,
};
mod home_recovery;
mod linear;
mod managed_access;
mod managed_source;
mod native_checkpoint_originals;
pub use managed_access::{
    AdmittedManagedIndexCoverage, BorrowedManagedCoverageFrame, BorrowedRealizedFootprintFrame,
    CapturedRealizedFootprint, ManagedCoverageDisposition, ManagedCoverageFrontier,
    ManagedCoverageRegion, ManagedCoverageStep, ManagedIndexCoverageAuthority,
    ManagedIndexCoverageDenial, ManagedIndexCoverageIssuer, RealizedFootprintAuthority,
    RealizedFootprintDenial, RealizedFootprintIssuer, VerifiedRealizedFootprint,
};
pub use native_checkpoint_originals::NativeCheckpointOriginalsVerified;
mod phase;
pub mod prelude;
mod proof;
pub mod raw;
mod recipe;
mod relational_publication_readmission;
mod release;
pub use relational_publication_readmission::RelationalPublicationReadmitted;
mod source_observation;
pub use application_publication::{
    AdmittedAuthoredOutputRetirement, AdmittedBranchSettlement,
    AdmittedCheckpointProgramActivation, AdmittedHistoricalOutputSelection,
    AdmittedProducerOutputRetirement, AdmittedRequiredOutputPublication,
    AdmittedRequiredOutputSuccession, AdmittedSettlementCoupling, BranchSettlementTarget,
    InstalledApplicationPublicationAuthority, InstalledApplicationPublicationOwner,
    RequiredOutputPublicationAuthority,
};
pub use managed_source::{
    AdmittedManagedIndexSourceAudience, AdmittedManagedIndexSourceCorrespondence,
    AdmittedManagedIndexSourceInitialization, ManagedIndexSourceAudienceAuthority,
    ManagedIndexSourceAudienceIssuer, ManagedIndexSourceCorrespondenceAuthority,
    ManagedIndexSourceCorrespondenceIssuer, ManagedIndexSourceInitializationAuthority,
    ManagedIndexSourceInitializationIssuer,
};
mod transition;
mod type_level;

pub(crate) use type_level::type_level_traits;

pub use crate::dx::{
    compose_ready, create, family_pair, gate_ready, join_ready, member, non_empty, pair,
    proof_flow, ready_now, recipe, retire, rewrite, supersede, sym, AdmittedBridgedRecipeDxExt,
    BasisPostureDxExt, BasisPostureKind, CheckedExecutionReadyRecipeDxExt,
    CheckedLoweredRecipeDxExt, CheckedProofOutcomeExecuteExt, CheckedProofOutcomeLowerExt,
    CheckedProofOutcomeReadyExt, CheckedProofOutcomeToAdmitExt, CheckedResolvedRecipeDxExt,
    CheckedUnresolvedRecipeDxExt, ExecutionReadyRecipeDxExt, FamilyActionDxExt, FamilyActionKind,
    FamilyPairDxExt, LoweredBridgedRecipeDxExt, LoweredFamilyProgramDxExt, LoweredRecipeDxExt,
    ProofFlow, ProofOutcome, ProofOutcomeKind, ReadyJoinRecipeDxExt, ReadyJoinSummary,
    RecipeStageDxExt, RecipeStageKind, ResolvedBridgedRecipeDxExt, ResolvedRecipeDxExt,
    UnresolvedRecipeDxExt,
};
pub use durable_publication::DurablyCommitted;
pub use home_binding::AdmittedApplicationHomeBinding;
pub use home_recovery::{
    CustodyReadmitted, FreshNativeInitialization, HomeAdmitted, QueryReadmitted,
    RelationalReadmitted, StoreRecovered, TransitionSettled, WorldReconciled,
};
pub use raw::PhaseMarker;
pub use raw::{
    admit_ready_and_execute_recipe, apply_contextual_transition, apply_transition,
    checked_admit_ready_and_execute_recipe, checked_readmit_ready_and_execute_recipe,
    compose_join_success_transition, compose_join_transition_outcome, compose_success_transition,
    compose_transition_outcome, readmit_ready_and_execute_recipe,
    resolve_checked_lower_and_admit_recipe, resolve_lower_and_admit_recipe,
    AdmitExecutionReadyRecipeTransition, AdmitRecipeTransition,
    CheckedAdmitExecutionReadyRecipeTransition, CheckedAdmitRecipeTransition,
    CheckedLowerRecipeTransition, CheckedReadmitLoweredForExecutionReadyTransition,
    CheckedResolveRecipeTransition, ContextualTransition, DeferredTransitionOutcome,
    DenialTransitionOutcome, ExecuteReadyRecipeTransition, ExecutionReadinessContext,
    ExecutionReadyAdmissionReadiness, FreshnessTransitionOutcome, LowerRecipeTransition,
    LoweredReadmissionContext, LoweredReadmissionReadiness, PreConstructionGate,
    ReadmitLoweredForExecutionReadyTransition, RecipeAdmissionReadiness, RecipeLoweringReadiness,
    RecipeResolutionContext, RecipeResolutionGate, ResolveRecipeTransition,
    SuccessfulTransitionOutcome, Transition, TransitionOutcome, TransitionReadiness,
};
pub use raw::{
    compose_join_ready_recipe_pair, fork_artifact_pair, join_artifact_pair, join_ready_recipe_pair,
    lower_deterministic_family_pair, resolve_family_symbol, AuthoritativeFamilyMember,
    CompositionFamilySymbol, FamilyLifecycleAction, FamilyResolvedReference, ForkOutputs2,
    JoinInputs2, LoweredFamilyProgram2,
};
pub use raw::{
    evaluate_freshness, take_sample, AssumptionBasis, AuthorityRevalidationRequired,
    AuthorityRevalidationRequiredBasis, BoundaryBridged,
    BoundaryBridgedAuthorityRevalidationRequiredBasis, BoundaryBridgedRebindRequiredBasis,
    BoundaryBridgedStaleReadableBasis, CurrentValidity, EvaluatedFreshness, FreshnessClass,
    FreshnessEvaluation, FreshnessPolicy, FreshnessSample, FreshnessScopedBasis, FreshnessSource,
    FreshnessVerdict, NoAssumptionBasis, RebindRequired, RebindRequiredBasis, StaleReadable,
    StaleReadableBasis,
};
pub use raw::{
    prove_derivation, prove_inversion, ActionMarker, DerivedFrom, InverseOf, Inverts, Performed,
};
pub use raw::{with_brand, Brand, Branded};
pub use raw::{
    Admitted, ExecutedRecipe, ExecutionReadyRecipe, Lowered, Recipe, RecipeStageMarker, Resolved,
    Unresolved,
};
pub use raw::{Artifact, ArtifactParts, ArtifactView};
pub use raw::{
    AuthorityMarker, AuthorityProves, AuthorityWitness, CanonicalOrder, CapabilityMarker,
    CapabilityWitness, Disjointness, ExecutionAuthorityMarker, NoProofs, Normalization, Proof,
    ProofMarker, ProofSet, ProofSetAuthorizedBy, ProofSetCons, StructuralProofAuthority,
    Uniqueness,
};
pub use raw::{Binding, BindingAxes};
pub use raw::{
    CanonicalUniqueVec, CanonicalVec, DisjointKeySetDenial, DisjointKeySetFamily,
    DisjointKeySetViolation, DisjointPair, ExactlyOne, NonEmpty, Pair, UniqueVec,
};
pub use raw::{LinearResource, TerminalReceipt, TerminalState};
pub use release::{AdmittedBlobReleaseProof, BlobReleaseProofDenial};
pub use source_observation::{
    AdmittedConditionalSourceObservation, ConditionalEvaluationSource,
    ConditionalSourceObservationAuthority, ConditionalSourceObservationOwner,
};

#[doc(hidden)]
pub use band::__band_guard_package_matches_any_prefix;

pub use home_recovery::SignalReadmitted;

mod branch_program_source;
pub use branch_program_source::{
    AdmittedBranchProgramSource, BranchProgramSourceAdmissionDenial,
    InstalledBranchProgramSourceAuthority, InstalledBranchProgramSourceOwner,
};

mod bridge_program_installation;
pub use bridge_program_installation::{
    BridgeProgramInstallationBinding, BridgeProgramInstallationDenial, InstalledBridgeProgramOwner,
};

mod reference_move;
pub use reference_move::{
    AdmittedReferenceMove, InstalledReferenceMoveAuthority, InstalledReferenceMoveOwner,
    ReferenceMoveAbilities, ReferenceMoveDecision, ReferenceMoveKind, ReferenceMoveScope,
};
