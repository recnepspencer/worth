# Execution domain measurements

The historical reference point is master at `38986f942c`. The source model loads each execution
crate with its own Rust module and import scope, including cross-crate
re-exports. It groups the resolved modules using [the domain order](domain-order.json).
A reference is one source file and one resolved defining item or module.
Unexpanded macros, inferred receiver types, and unresolved paths are outside the
reference count.

| Measurement | Master at `38986f942c` | Step 1 | Step 2A | Step 2B | K1 governance | K1 CommitPlan | Dead door cleanup |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Cross-domain references | 11,706 | 11,686 | 12,527 | 14,232 | 14,155 | 14,162 | 14,155 |
| Cross-domain type references | 7,679 | 7,664 | 8,543 | 10,320 | 10,257 | 10,260 | 10,255 |
| Upward edges | 40 | 40 | 38 | 38 | 38 | 38 | 38 |
| Upward references | 2,094 | 2,085 | 1,943 | 1,862 | 1,830 | 1,829 | 1,821 |
| Upward type references | 1,912 | 1,904 | 1,763 | 1,684 | 1,663 | 1,662 | 1,656 |
| Kernel upward references | 1,107 | 1,102 | 1,033 | 957 | 930 | 929 | 926 |

| Ratchet | Step 1 | Step 2A | Step 2B | K1 governance | K1 CommitPlan | Dead door cleanup |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| F1 Split modules | 47 | 47 | 46 | 46 | 46 | 46 |
| F2 Source twins | 0 | 0 | 0 | 0 | 0 | 0 |
| F3 Cross-crate trait implementations | 94 | 94 | 94 | 94 | 94 | 94 |
| F4 Erasure and downcasts | 623 | 623 | 622 | 622 | 612 | 600 |
| F5 Forwarding | 480 | 480 | 480 | 469 | 464 | 435 |
| F6 Cross-crate re-exports | 2,608 | 2,558 | 2,426 | 2,422 | 2,422 | 2,422 |
| F7 Unreachable public items | 1,367 | 1,367 | 1,367 | 1,367 | 1,366 | 1,329 |
| F8 Compatibility mechanisms | 15 | 15 | 15 | 15 | 15 | 15 |
| F9 Kernel feature names | 0 | 0 | 0 | 0 | 0 | 0 |

Step 1 landed at `03f4c3e681`. Step 2A landed at `49a7b540d9`. The gate
caps every upward edge using [the coupling baseline](coupling-baseline.json).
Direct imports make more downward references visible to the source model.
F9 applies when the split introduces the kernel crate.

The split crate visibility check uses the public-reach inventory and checks each
crate-local bare `pub` item against the
[generated baseline](../../../tools/boundary-check/config/split-crate-pub-baseline.txt).
Consumer exports are resolved from the Query entry audiences in
[the boundary policy](../../../tools/boundary-check/config/road1.toml).
Internal facade re-exports still contribute reach to F7.
When a baseline entry becomes unnecessary, regenerate the file from the root.
The command refuses new entries, and CI compares the file against the PR base.

```sh
cargo run --manifest-path tools/boundary-check/Cargo.toml -- --update-baseline --root . > /tmp/split-crate-pub-baseline.txt &&
    mv /tmp/split-crate-pub-baseline.txt tools/boundary-check/config/split-crate-pub-baseline.txt
```

## Step 2 vocabulary placements

Step 2A moved 38 definitions. The advancement denial shares the resource and
interruption vocabulary in execution contracts. The advancement phase and its
sealed request custody live in execution runtime. Handler outcomes retain their
concrete denial conversions.

Step 2B removes 56 of the 554 Step 2A type definitions from the
upward inventory. Execution contracts own the shared value, phase, and
denial vocabularies. Execution runtime owns boxed authorization, attempt,
idempotency, and recovery refusals. Retained recovery denials keep their original
journal, correction material, and idempotency causes. Home retirement reads
their owning facades directly.

## Step 3 K1 governance lifecycle

One sealed `GovernanceLifecycleKind` declares each lifecycle's binding, exact
facts and effects, currentness, and outcome. The generic materializer moves the
binding into the program. Generic commit, readmission, and replay carry that
binding through settlement and return the typed predecessor when settlement stops.

The dedicated file classification in #764 gives the following physical line
counts. The same classification is applied to the issue baseline, the
`origin/master` starting point, and the sealed implementation. Shared owners
contribute to the coupling and forwarding measurements above.

| Lifecycle | #764 baseline | Before K1 | After K1 |
| --- | ---: | ---: | ---: |
| Elevation request | 696 | 696 | 338 |
| Elevation approval | 874 | 874 | 294 |
| Elevation close | 1,122 | 1,114 | 505 |
| Mandatory review | 1,065 | 1,068 | 472 |
| Capability revocation | 659 | 660 | 514 |
| Delegation activation | 519 | 517 | 349 |
| Total | 4,935 | 4,929 | 2,472 |

## Step 3 K1 commit plan

Submit an effect program and `CommitPlan::ordinary(idempotency)` through
`compare_and_commit`. An ordinary plan checks publication posture and then
requires original-program evidence when the installed contract declares
correction disclosure. An elevation binding is refused before lane-specific
denials. The other posture denials retain their order after lane admission.

`in_advancement` borrows an existing phase. `within_request` also carries
the caller's execution request. The funded default opens its own advancement.
The direct, conditional, program-action, output-producer, required-output
source, and authored-envelope lanes share the same ordinary guards.
`retain_output_observation` and `retain_client_observation` select their
independent retention options. `causality` selects ordinary publication,
dry run, or an admitted recorded correction.

An authored envelope carries its branch coordination and typed outer runtime
together with the unseen-prefix claim. Only that lane can supply the pair.
Lifecycle plans consume the exact sealed governance program and carry the
currentness declared by its kind. Selecting lifecycle currentness, or
combining lifecycle publication with ordinary causality, observation, or
envelope builders, is unavailable. The old internal signatures nominally
accepted lifecycle currentness together with pending aftermath. The sealed
governance callers supplied no such combination. The Lean correspondence
covers the historical entrances with the options and custody of their
reachable callers.

The commit-plan change removes 10 erasures or downcasts and five forwarding
sites, and reduces the kernel-to-composition edge from 146 references to 145.

## Step 3F typed commit effects

The kernel issues two phase-specific loans through its commit-effects contract.
During writer registration, aftermath contributes causality and dispatch
records to the writer's existing native batch. The contributor owns the
record encoding and returns the pending dispatch identity to application
registration. Native validation and the original WAL member cover the
whole batch.

During Native publication preflight, the kernel emits the borrowed canonical
touches and lineage events together with the candidate that can install the
prepared effect. The outputs domain resolves postings and stages the marks
through that candidate. It also completes performed output lineage and
retires displaced settlements under the existing branch coordination.

Both dispatches use stack values and borrow existing custody. Three Quint
mutants independently remove record staging, atomic flushing, or record
recovery, and the commit/outbox court emits ITF observations around the
World compare and after successful publication. The Lean invalidation model
equates the emitted change stream with direct marking.

On the same source resolver, K2 reduces kernel-to-outputs references from
145 to 144 and kernel-to-aftermath references from 127 to 126. Total kernel
upward references shrink from 901 to 899. The split public baseline drops
11 entries.

## Step 2B upward type reference inventory

The source resolver reports 498 remaining definitions. Each list below
starts with the defining execution crate and domain. An assembly, receipt,
projection, or denial carrying a feature phase, native lease, installed
binding, or retained owner remains part of that feature contract. A cross-feature
entry without a named kernel contract requires an owner ruling in Step 4.

### K1 — Specialized programs and lifecycle outcomes (55)

- `attempt` / composition — `WorkflowDefinitionCurrentness`
- `attempt` / governance — `WorthQueryApprovedElevation`, `WorthQueryCapabilityRevocationBinding`,
  `WorthQueryDelegationActivationBinding`, `WorthQueryElevationApprovalBinding`,
  `WorthQueryElevationApprovalOutcome`, `WorthQueryElevationCloseBinding`,
  `WorthQueryElevationCloseOutcome`, `WorthQueryElevationRequestBinding`,
  `WorthQueryElevationRequestOutcome`, `WorthQueryMandatoryReview`,
  `WorthQueryMandatoryReviewBinding`, `WorthQueryMandatoryReviewOutcome`,
  `WorthQueryRequestedElevation`, `WorthQueryReviewedElevation`
- `attempt` / workflow — `AdmittedWorkflowDispositions`, `LocalActionSettlementProof`,
  `PerformedWorkflowDefinitionRetirement`, `PublishedWorkflowDefinitionRef`,
  `PublishedWorkflowInstanceRef`, `PublishedWorkflowProposalRef`, `WorkflowAdmittedActor`,
  `WorkflowBirthBindingProof`, `WorkflowCapturedInputContract`, `WorkflowCapturedInputs`,
  `WorkflowDeadline`, `WorkflowDefinitionCompilationReuse`, `WorkflowInstanceProgressKey`,
  `WorkflowInstanceProgressRetention`, `WorkflowOperationAuthority`,
  `WorkflowOperationInternalPort`, `WorkflowOperationSettlementBasis`, `WorkflowStepAllowance`,
  `WorkflowSuccessionBindingProof`, `WorthQueryWorkflowAdoptionInventory`,
  `WorthQueryWorkflowApprovalAuthorityBasis`, `WorthQueryWorkflowDispositions`,
  `WorthQueryWorkflowInstanceDiscoveryIntent`
- `execution` / composition — `WorthQueryAdmittedProgramOperation`
- `lineage` / workflow — `WorkflowOperationOrigin`
- `query` / workflow — `PerformedWorkflowApproval`, `PerformedWorkflowAssessmentEvidence`,
  `PerformedWorkflowProposal`, `PerformedWorkflowTransition`, `WorkflowApprovalBodyDenial`,
  `WorkflowApprovalBodyPreparation`, `WorkflowInstancePreparationDenial`, `WorkflowProgressOutcome`,
  `WorkflowProposalOutcome`, `WorkflowProposalPreparationDenial`,
  `WorkflowTransitionPreparationDenial`, `WorthQueryWorkflowDefinitionPublicationAdapter`,
  `WorthQueryWorkflowDefinitionRetirementAdapter`, `WorthQueryWorkflowInstanceAdapter`,
  `WorthQueryWorkflowProposalAdapter`

### K2 — Publication effects, their delivery, and retained commit evidence (124)

- `attempt` / aftermath — `BeforeWorldQueryReservation`, `CommittedAftermathCausalityExt`,
  `CorrectionMaterialOwner`, `QueryDurablePreparationGuard`, `QueryInboundAcceptedMessage`,
  `SharedUnpublishedIdempotencyStore`, `WorthQueryAcceptedInboundOccurrence`,
  `WorthQueryActiveReversalProgress`, `WorthQueryAdmittedIdempotencyRead`,
  `WorthQueryCanonicalCompletionRow`, `WorthQueryCorrectionHistoryPageAllocation`,
  `WorthQueryCorrectionHistoryProgress`, `WorthQueryDispatchJournal`,
  `WorthQueryInboundOccurrenceClaims`, `WorthQueryInboundTerminalOwnerResult`,
  `WorthQueryLiveDeliverySource`, `WorthQueryLivePredicatePreparation`,
  `WorthQueryLivePublicationReservation`, `WorthQueryLiveSubscription`,
  `WorthQueryPendingAftermathCausality`, `WorthQueryRecoveryEffectAuthority`,
  `WorthQueryRecoveryHandle`, `WorthQueryRecoveryHandleAuthorityIdentity`,
  `WorthQueryRecoveryHandleBinding`, `WorthQueryRecoveryHandleIdentity`,
  `WorthQueryRecoveryInspectAuthority`, `WorthQueryRecoverySafeRetryAdmission`,
  `WorthQueryRecoveryTransitionDenial`, `WorthQueryUnpublishedIdempotencyReservation`,
  `WorthQueryUnpublishedIdempotencyStore`
- `lineage` / aftermath — `OriginalCorrectionDisclosure`, `WorthQueryCanonicalCorrectionFact`,
  `WorthQueryCommittedAftermathCausality`, `WorthQueryDispatchOutboxRecord`,
  `WorthQueryDispatchOutboxRestoredFields`, `WorthQueryExternalEffectDispatch`,
  `WorthQueryPendingDispatchOutbox`, `WorthQueryRecordedCorrectionSource`,
  `WorthQueryRetainedPreImage`, `WorthQueryUnpublishedIdempotencyDisposition`
- `lineage` / outputs — `ApplicationOutputLineageInternalPort`, `CheckpointDecodeDenial`,
  `CheckpointMetadataFunding`, `ComparableSourceFacts`, `Comparator`,
  `CompletedComputationRetention`, `ComputationPrior`, `CoupledOutputCompletion`, `FactPayload`,
  `FactSequence`, `InstalledProducerEdition`, `ManagedCleanupPublication`, `NativeComputationReads`,
  `NativeFactPayloadBuilder`, `ObservedSourcePublication`, `OriginalSettledProducerObservation`,
  `OutputSourceAddress`, `PostconditionCarry`, `PostingContinuation`, `PublishedStableLineage`,
  `QualifiedOutputSource`, `QueryObligationHistory`, `RecordedSettlementIdentity`,
  `RequiredWorkMembership`, `SettlementProducerIdentity`, `SettlementReceiptCustody`,
  `SharedOutputLineage`, `SourceInvalidationOwner`, `SourceSettlementCurrentness`,
  `WorthQueryApplicationOutputAdoption`, `WorthQueryApplicationOutputLineage`,
  `WorthQueryComputationPartitionStop`, `WorthQueryHistoricalProducerRead`,
  `WorthQueryOutputDemandDenial`, `WorthQueryOutputDemandDenialKind`, `WorthQueryOutputDemandKey`,
  `WorthQueryOutputDemandRegistry`, `WorthQueryOutputDemandSettlement`,
  `WorthQueryOutputReadinessDeliveryEvidence`, `WorthQueryPartitionedComputationDenial`,
  `WorthQueryProducerObservationReadDenial`, `WorthQueryRestoredAcceptedOutput`,
  `certification::current_basis::CurrentBasis`
- `query` / outputs — `CapturedAuthoredEditStage`, `CoupledApplicationAssembly`, `CurrentProof`,
  `InstalledProducerEditionExt`, `OriginalSettledProducerObservationExt`,
  `OutputDemandSettlementCurrentExt`, `OutputDemandSettlementReusedExt`,
  `OutputDemandSettlementRuntimeExt`, `PendingProducerPublication`, `UnseenAuthoredEnvelope`,
  `VerifiedAppliedParent`, `WorthQueryAdmittedOutputDemand`,
  `WorthQueryApplicationConditionalProducerAccess`, `WorthQueryApplicationProducerBinding`,
  `WorthQueryApplicationProducerProvider`, `WorthQueryBridgeGranularDeliveryCounters`,
  `WorthQueryCapturedProducerInputs`, `WorthQueryCompletedOriginalReadOutputs`,
  `WorthQueryCompletedPartitionedComputation`, `WorthQueryCompletedReadOutputs`,
  `WorthQueryCompletedRequiredOutputs`, `WorthQueryComputationReader`,
  `WorthQueryDerivedRelationCountOwner`, `WorthQueryGranularInvalidationDeliveryBatch`,
  `WorthQueryGranularInvalidationInstallation`, `WorthQueryGranularInvalidationObservation`,
  `WorthQueryGranularSourceReadBasis`, `WorthQueryInstalledApplicationConditionalRegistry`,
  `WorthQueryInstalledApplicationProducerRegistry`, `WorthQueryInstalledPartitionedComputation`,
  `WorthQueryOriginalOutputDemand`, `WorthQueryOriginalReadOutputDenial`,
  `WorthQueryOutputDemandAdvance`, `WorthQueryOutputDiscoveryRecipe`,
  `WorthQueryPartitionedComputationOwner`, `WorthQueryPreparedPartitionedComputation`,
  `WorthQueryProducerInputCaptureContract`, `WorthQueryProducerInputCaptureHandler`,
  `WorthQueryProducerInputReader`, `WorthQuerySelectedApplicationProducer`,
  `WorthQueryWorkflowAssessmentOutputFamily`

### K3 — Invariant execution and projection custody (25)

- `lineage` / invariants — `CallShape`, `CallShapeTransition`, `ConsumedOutputEvidence`,
  `DecisionReads`, `NativeIdentity`, `NativeProjectionRead`, `NativeRead`,
  `OperationMutationTargetPort`, `WorthQueryApplicationInvariantProjectionReader`,
  `WorthQueryApplicationOperationInvariantProjectionReader`, `WorthQueryCurrentOutputDenial`,
  `WorthQueryInvariantEntityIdentity`, `WorthQueryInvariantMutationTarget`,
  `WorthQueryInvariantProjectionWorkBudget`, `WorthQueryInvariantRelation`,
  `WorthQueryOperationProjectionDenial`, `WorthQueryRealizedProjectionScope`
- `query` / invariants — `BeforeDecisionReader`, `BeforeEntity`, `BeforeNameResolution`,
  `BeforeRelation`, `OperationReaderOriginalExt`, `OperationReaderPredecessorExt`,
  `WorthQueryApplicationInvariantFactories`, `WorthQueryApplicationInvariantSchemaResolver`

### K4 — Handlers, their inputs, and decision plans (5)

- `lineage` / composition — `WorthQueryDecisionPlan`
- `lineage` / read — `FragmentDenial`
- `query` / composition — `OperationHandler`, `PreparedMutationInputs`,
  `WorthQueryCompletedMutationCandidate`

### K5 — Selected request context and operation admission (15)

- `attempt` / authorization — `OperationAdmission`, `ReadCompletionAdmission`,
  `WorthQueryAdmittedApplicationOperation`, `WorthQueryAdmittedOperation`
- `attempt` / kernel — `WorthQueryApplicationAttemptAffinity`, `WorthQueryApplicationAttemptBasis`
- `execution` / product — `WorthQuerySelectedProductOperation`
- `lineage` / authorization — `AdmittedRequestCurrentness`
- `lineage` / product — `SelectedQueryOrigin`
- `query` / authorization — `BorrowedReadOperationAdmission`, `DiagnosticComparisonAdmission`
- `query` / product — `SharedSelectedProductOperation`, `WorthQueryProductEntry`,
  `WorthQueryProductQueryControls`, `WorthQuerySelectedProductOperation`

### K6 — Runtime and composition state dependencies (13)

- `attempt` / composition — `WorthQueryApplicationAttemptOperationControl`
- `execution` / composition — `ApplicationRuntimePublication`, `PendingResourceRegistry`,
  `WorthQueryPrimaryGraphApplicationRuntime`, `WorthQueryProgramApplicationRuntime`
- `execution` / conditional — `WorthQueryConditionalApplicationRuntimeInstallation`
- `lineage` / composition — `WorthQueryPrimaryGraphPublication`
- `lineage` / kernel — `PrimaryGraphInternalPort`
- `query` / composition — `ApplicationRuntimeCoreInternalPort`, `WorthQueryApplicationRuntimeCore`,
  `WorthQueryPrimaryGraphApplicationRuntime`, `WorthQueryPrimaryGraphApplicationRuntimeInner`
- `query` / kernel — `ExecutionRuntimePrimaryGraphPort`

### Step 4 — Domain ownership rulings (261)

- `attempt` / aftermath from outputs — `MaterialPublication`
- `attempt` / authorization from kernel — `AuthenticatedPrincipalInternalPort`, `BrandTag`,
  `CapabilityAuthorizationRefresh`, `SourceReadSupport`, `WorthQueryApplicationCommitAuthorization`,
  `WorthQueryAuthenticatedPrincipal`, `WorthQueryAuthorizationDecisionFact`,
  `WorthQueryCommitAuthorizationBasis`, `WorthQueryInstalledAuthorizationRegistry`,
  `WorthQueryPrincipalCurrentnessDependency`, `WorthQueryProviderAuthorizationDecisionFacts`,
  `WorthQueryProviderCommitAuthorization`, `WorthQueryProviderDecisionFactBinding`,
  `WorthQueryResolvedPrincipalEvidence`, `WorthQueryRetainedAuthorizationDecisionFacts`,
  `WorthQueryRetainedCapabilitySupport`
- `attempt` / composition from aftermath — `RecordedCompletionContinuation`
- `attempt` / composition from aftermath, kernel — `InstalledTransportCompletion`,
  `WorthQueryInstalledTransportCompletionBinding`, `WorthQueryPerformedInboundCompletion`,
  `WorthQueryUnpublishedInboundCompletion`
- `attempt` / composition from kernel — `InstalledTransportCloseCustody`,
  `PerformedInstalledTransportCompletion`, `WorthQueryInboundAdmissionDenial`,
  `WorthQueryInboundReceipt`, `WorthQueryRecoveredProgramOutputSource`,
  `WorthQuerySourcePublicationHeadForTest`, `WorthQuerySourcePublicationImageForTest`,
  `WorthQueryWorkflowHistoryPage`, `WorthQueryWorkflowReadBasis`
- `attempt` / composition from kernel, workflow — `WorthQueryWorkflowHistoryEntry`,
  `WorthQueryWorkflowRecordedActor`
- `attempt` / composition from workflow — `WorthQueryWorkflowApprovalRead`,
  `WorthQueryWorkflowHistoryAudit`
- `attempt` / kernel from substrate — `PrimaryDecisionReadSetComparison`, `RegisteredPrimaryRead`
- `attempt` / product from kernel — `AdmittedSuccessor`,
  `WorthQueryAdmittedApplicationConditionalDefinition`,
  `WorthQueryApplicationConditionalDefinitionParts`,
  `WorthQueryCheckedApplicationConditionalDefinition`
- `attempt` / read from kernel — `WorthQueryObservedResultSet`
- `attempt` / workflow from authorization — `ActorCodecFunding`, `DecodedApprovalLineage`,
  `FundedActorText`, `ReadmittedWorkflowActor`, `WorkflowRecordedActorObservation`,
  `WorthQueryWorkflowApprovalDependencies`
- `execution` / composition from kernel — `WorthQuerySupportedProgramRecord`,
  `WorthQueryUnpublishedProgramOutputSource`, `WorthQueryWorkflowVocabulary`
- `execution` / composition from outputs — `WorthQueryApplicationResourceProvider`
- `execution` / composition from product — `WorthQueryBranchCatalogDenial`
- `execution` / product from kernel — `WorthQueryPreparedCorrectionSource`
- `lineage` / authorization from kernel — `WorthQueryDecisionScopeWitness`,
  `WorthQueryOperationScopeBinding`
- `lineage` / invariants from authorization, read — `CapturedReadFootprint`, `KeptAnswer`,
  `KeptAnswers`, `ReadFootprintRecorder`
- `lineage` / invariants from outputs — `ApplicationInvariantProjectionExecutionInternalPort`,
  `ComputationCallCharge`, `ComputationCallSequence`, `CurrentOutputDenialInternalPort`,
  `EvidenceView`, `ObservedOutputCandidate`, `PreparedCurrentInputs`, `RefusalProofs`,
  `SelectedPendingConsumedOutput`, `WorthQueryComputationManagedIndexDenial`,
  `WorthQueryInvariantDecisionPlanDenial`, `WorthQueryOutputAvailabilityDenial`
- `lineage` / invariants from outputs, read — `WorthQueryInvariantProjectionDenial`
- `lineage` / invariants from read — `NativeReadAccess`, `SourceAccess`,
  `WorthQueryInvariantProjectionDenialKind`, `WorthQueryOperationProjectionDenialKind`
- `lineage` / outputs from read — `WorthQueryManagedComputationCheckpoint`
- `lineage` / product from aftermath, conditional, kernel, substrate —
  `ProductUnpublishedApplicationInternalPort`
- `lineage` / product from kernel — `WorthQueryProductPreparationPending`,
  `WorthQueryProductPreparationRefused`, `WorthQueryProductUnpublishedApplication`
- `lineage` / product from kernel, outputs — `WorthQueryProductUnpublishedRecovery`,
  `WorthQueryProductUnpublishedRecoveryReleaseFailure`
- `lineage` / read from kernel — `BeforeBasis`, `CandidateEntity`,
  `CapturedApplicationQueryParameters`, `CapturedManagedInfluence`, `CheckedRealizedSource`,
  `ErasedCandidate`, `ErasedDecisionFragmentReader`, `ErasedProducerFragmentReader`,
  `FragmentWritingViewInternalPort`, `IndexedRelationObservation`, `Inspecting`, `ObservedEntity`,
  `ObservedQueryExpressionContext`, `ObservedTarget`, `PreparedSourceFactMaterialization`,
  `Readable`, `Reading`, `RetainedExpressionContext`, `RootPathSelection`,
  `SourceExpectationDenialInternalPort`, `SourceFactExpansionControl`, `SourceFactLocator`,
  `SourceFacts`, `SourceFactsBuilder`, `SourceReadVerification`, `StructuralWalkKey`,
  `StructuralWalkObservation`, `View`, `WorthQueryApplicationReadObservation`,
  `WorthQueryBoundSourceExpectation`, `WorthQueryManagedIndexDenialCause`,
  `WorthQueryObservedAdjacencyRevision`, `WorthQueryObservedSource`,
  `WorthQueryObservedSourceMeaning`, `WorthQueryReadingTable`,
  `WorthQueryRetainedObservedParameters`, `WorthQuerySourceExpectationDenial`, `Writing`,
  `fragment_view::access::CurrentBasis`
- `query` / authorization from kernel — `WorthQueryAdmittedApplicationCapabilityAccess`,
  `WorthQueryApplicationQueryGovernance`, `WorthQueryPendingApplicationQueryGovernance`
- `query` / composition from authorization, kernel — `WorthQueryApplicationInspectionTarget`
- `query` / composition from kernel — `InstalledTransportResumeOutcome`,
  `WorthQueryAdmittedInboundOccurrence`, `WorthQueryApplicationLiveDeliveryCloseReceipt`,
  `WorthQueryAuthenticatedInboundOccurrence`, `WorthQueryCertificationApplicationWork`,
  `WorthQueryCertificationCostObservation`, `WorthQueryCertificationCostRuntimeExt`,
  `WorthQueryCertificationCostScope`, `WorthQueryCertificationWorldHistory`,
  `WorthQueryCertificationWorldRetention`, `WorthQueryCorrelatedInboundOccurrence`,
  `WorthQueryInboundCostObservation`, `WorthQueryInboundMaintenanceReport`,
  `WorthQueryInboundTerminalObservation`, `WorthQueryInboundVerifierHandle`,
  `WorthQueryOracleHistoryPageForTest`, `WorthQueryOracleOccurrenceForTest`,
  `WorthQueryOracleSignalMovementForTest`
- `query` / composition from kernel, outputs, substrate — `WorthQueryHomeRetirementDenial`
- `query` / composition from read — `WorthQueryApplicationQueryObservation`
- `query` / composition from workflow — `WorthQueryWorkflowAudit`,
  `WorthQueryWorkflowTransitionActors`
- `query` / conditional from kernel — `QueryAuthoredPredicateProvider`,
  `QueryTemporalPredicateProvider`, `WorthQueryConditionalClockHandle`
- `query` / conditional from kernel, outputs — `ConditionalClockLease`,
  `WorthQueryConditionalRuntimeInstallationDenial`,
  `WorthQueryConditionalRuntimeInstallationDenialKind`
- `query` / conditional from outputs — `ConditionalDefinitionDeclarations`,
  `InstalledConditionalRoute`, `QueryConditionalComputeContext`, `WorthQueryConditionalTruthBasis`,
  `WorthQuerySelectedSignalProjections`
- `query` / governance from authorization — `WorthQueryObservedDelegationSupport`
- `query` / outputs from read — `ProducerOriginalReadAccess`, `ProducerPredecessorReadAccess`
- `query` / product from kernel — `WorthQueryAdmittedApplicationConditionalDefinitionRuntimeExt`
- `query` / product from kernel, outputs — `WorthQueryCorrectionIntent`
- `query` / product from read — `CurrentReadControlRuntimeExt`, `SelectedPermissionSecurityStop`,
  `WorthQueryProductSecurityBasis`, `WorthQuerySelectedPermissionSecurityBasis`
- `query` / read from authorization — `PreparedSelectedReadIndexes`
- `query` / read from authorization, kernel — `ApplicationQueryNativeAccess`,
  `WorthQueryApplicationQueryAccessContext`
- `query` / read from kernel — `AppliedManagedSourceSupport`, `AppliedQuerySupport`,
  `BoundStableObservedSourceFacts`, `HistoryMetadataAdmission`, `IndexRows`,
  `ManagedDerivedViewRegistry`, `PlannedBatchItem`, `PredicatePreparationFactory`,
  `PredicatePreparationOwner`, `PreparedManagedViewPublication`, `SourceQueryReadClosure`,
  `SourceQueryReaderAccess`, `ViewPublicationBasis`, `WholeResultLiveStageForTest`,
  `WorthQueryAdmittedApplicationHistoryCapture`, `WorthQueryAdmittedApplicationQueryControls`,
  `WorthQueryAdmittedApplicationQueryPlan`, `WorthQueryAdmittedDisclosedApplicationResult`,
  `WorthQueryApplicationAuthorizationWorkEvidence`, `WorthQueryApplicationBasisLease`,
  `WorthQueryApplicationBasisObservation`, `WorthQueryApplicationBasisObserver`,
  `WorthQueryApplicationBatchResult`, `WorthQueryApplicationContinuationPageResult`,
  `WorthQueryApplicationHistoryCaptureResult`, `WorthQueryApplicationHistoryCursor`,
  `WorthQueryApplicationHistoryDenial`, `WorthQueryApplicationHistoryEntry`,
  `WorthQueryApplicationHistoryPage`, `WorthQueryApplicationLiveControls`,
  `WorthQueryApplicationLiveLease`, `WorthQueryApplicationLiveOutcome`,
  `WorthQueryApplicationLiveUpdate`, `WorthQueryApplicationOneShotResult`,
  `WorthQueryApplicationOutputDemandDisclosure`, `WorthQueryApplicationOutputDemandSource`,
  `WorthQueryApplicationQueryAccessReceipt`, `WorthQueryApplicationQueryBasisCustody`,
  `WorthQueryApplicationQueryBatchAdmission`, `WorthQueryApplicationQueryBatchReadPlan`,
  `WorthQueryApplicationQueryComponent`, `WorthQueryApplicationQueryComponents`,
  `WorthQueryApplicationQueryContinuation`, `WorthQueryApplicationQueryControls`,
  `WorthQueryApplicationQueryOrbit`, `WorthQueryApplicationQueryResumeControls`,
  `WorthQueryApplicationQueryRootPathStepRead`, `WorthQueryApplicationQueryWorkEvidence`,
  `WorthQueryApplicationWholeResultLiveLease`, `WorthQueryApplicationWholeResultLiveOutcome`,
  `WorthQueryApplicationWholeResultLiveSnapshot`, `WorthQueryApplicationWholeResultLiveUpdate`,
  `WorthQueryCapturedApplicationHistorySubjects`, `WorthQueryDependentPairReadContext`,
  `WorthQueryDerivedPairReadPlans`, `WorthQueryManagedDerivedMemberToken`,
  `WorthQueryManagedDerivedStorageQuote`, `WorthQueryManagedDerivedValue`,
  `WorthQueryManagedDerivedView`, `WorthQueryManagedDerivedViewReconciliation`,
  `WorthQueryManagedDerivedViewSnapshot`, `WorthQueryManagedIndex`,
  `WorthQueryManagedIndexContentReadDenial`, `WorthQueryManagedIndexRefinementProvider`,
  `WorthQueryManagedIndexWatch`, `WorthQueryManagedIndexWatchOutcome`,
  `WorthQueryManagedIndexWatchUpdate`, `WorthQueryPendingSourceExpectation`,
  `WorthQueryPrimaryGraphApplicationReadinessSnapshot`, `WorthQueryRequiredSetCurrentnessDenial`,
  `WorthQueryRetainedQueryDependencies`, `WorthQuerySharedLiveRuntime`
- `query` / read from kernel, substrate — `AdmittedOrderedIndexFold`,
  `WorthQueryManagedIndexCandidateWriter`, `WorthQueryManagedIndexFold`,
  `WorthQueryManagedIndexNodeId`, `WorthQueryManagedIndexNodeRegion`,
  `WorthQueryManagedIndexNodeWriter`, `WorthQueryManagedIndexNodes`,
  `WorthQueryManagedIndexPredicateProvider`, `WorthQueryManagedIndexProbeValue`,
  `WorthQueryManagedIndexProvider`, `WorthQueryManagedIndexRangeFold`,
  `WorthQueryManagedIndexSourceChange`, `WorthQueryManagedIndexSourceRow`,
  `WorthQueryManagedIndexSourceRows`, `WorthQueryManagedIndexSourceSlot`,
  `WorthQueryManagedIndexSummarySources`
- `query` / read from substrate — `WorthQueryManagedIndexRowRefinement`

## Step 3C — Handler and request contracts

The handler trait sits with the decision and candidate interfaces in the
execution kernel modules. The lineage handler module owns the outcome, the
decision plan, and its owner-side completion. The request compute modules in
the domain order carry work and results for both handlers and producers.
Producer input capture binds its typed payload to preparation before it hands
off the request. The installed handler registry still owns lookup for its
heterogeneous binding table.

The contracts substrate owns the advancement denial, and the runtime
substrate owns the live phase and its custody checks. Execution callers
import those checks through the runtime's internal facade. Selected request
basis, provenance, query controls, and shared selection custody live in
kernel modules. Product code selects the occurrence and binds its application
basis before sharing. The Host phase still exposes its checked operations.

K4 and K5 require no new execution-family implementation contract. The domain
crate split can move these modules from their current execution packages as
their remaining dependencies converge.

## Step 3E — Specialized publication and candidate evaluation

`worth-query-execution-kernel` owns the sealed specialized publication
receiver. The Query publication owner implements its contract once for the
typed preparation carrier. Governance keeps its exact binding and declared
currentness. Workflow definition publication and retirement readmit the
candidate before presenting the installed program. Instance start, proposal,
advance, cancellation, and deadline settlement present the program first.
The same settlement boundary consumes the candidate and projects the typed
outcome, including a recovered commit. Common effect-program assembly carries
the author's exact ordered effects and currentness observations.

The kernel also owns the staged candidate evaluation contract.
`worth-query-execution-invariants` supplies its single implementation.
Composition injects the evaluator when installing the primary provider.
Both the application candidate route and coupled settlement call it after
staging and before they can bind a validated candidate for publication.
Each route keeps its existing optional managed-source context and execution
allocation policy.

## Compile-time baseline

[The frozen commit list](churn-commits.txt) includes execution family edits
from November 22, 2026 UTC onward and excludes commits that changed more than
150 files. The replay measures reuse in the four horizontal execution crates.
Changes to a substrate crate still reach the layers that depend on it.
[The before score](churn-baseline.json) is a median of zero reusable
production lines, with 198 full recompiles across 306 commits (64.71%).
[Edit reach](edit-reach-baseline.json) records the affected packages for each
execution crate in every measured workspace.

Run the following from the source revision being measured.

```sh
python3 scripts/query_split/module_coupling.py domains workspaces/worth-query/crates \
    plans/query-split/execution-domains/domain-order.json --out /tmp/execution-coupling.json
python3 scripts/query_split/churn_replay.py score --execution-family \
    plans/query-split/execution-domains/churn-commits.txt --out /tmp/execution-churn
python3 scripts/query_split/structural_measures.py --execution-family --out /tmp/execution-structure
cargo run --manifest-path tools/boundary-check/Cargo.toml -- execution-baseline --root .
```
