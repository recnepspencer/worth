# worth-runtime-bridge

`worth-runtime-bridge` is the causal protocol boundary between authoritative
Relational truth and derived Signal computation.

Use it when one runtime must translate committed semantic changes, snapshots,
branches, history, or writeback across that boundary without giving either
side the other side’s authority.

For Query-installed conditional operations, application and domain code starts
at `worth_query_decl::facade` and `worth_query_host::facade`. Query runtime construction supplies the
Bridge, Signal graph, semantic correspondences, and volatile providers. Domain
packages do not call Bridge APIs directly.

## Live subscriptions

Platform composition can call `RuntimeBridge::subscribe` with Signal recipe
targets, a Relational branch, or both. A recipe binding issues a target through
`live_subscription_target()`. Signal delivers one observation per committed
transaction using the requested Visited, Recomputed, or MeaningfulChange policy.
The MeaningfulChange policy can narrow a target to an aspect mask and partition.
Local Signal targets use the unsealed Bridge observer registry. Node observation
on a sealed Home requires a Signal owner-service subscription port.

Call `add_consumer` for an independent cursor on the shared window. An optional
`BridgeLiveSubscriptionWake` pulses when work is queued, when backpressure
rejects delivery, and when the subscription closes. Capture the wake generation
before reading and use `wait_since` with a timeout if the cursor is open and has
no work.

`KeepLatest` reports superseded entries as coalesced. `BoundedBatch` applies the
chosen backpressure policy when the shared window fills. `read` returns retained
entries and losses since acknowledgement. Acknowledge a batch after applying
the entries and reconciling any gaps. For Relational recovery, Bridge supplies
the last acknowledged commit and patch position, plus the latest routed
position in the batch. The canonical Relational source owns patch retention.

Drop a consumer to release its cursor. Drop or unsubscribe the subscription to
close all of its consumers and detach the Signal observation. The last owning
Bridge handle also closes its subscriptions. `BridgeLiveDeliveryBatch::order_causes`
applies mixed-cause ordering to the batch alongside admitted temporal or async
causes. Acknowledgements follow delivery sequence.

## What The Bridge Owns

The Bridge owns:

- deterministic truth-change routing
- authoritative source and snapshot binding
- installed correspondence from semantic truth dependencies to exact Signal
  graph, node, partition, and aspect targets
- exact or explicitly widened delivery precision
- lowering portable conditional meaning into installed Signal contracts
- branch-local speculation and promotion boundaries
- causal diagnostics and boundary receipts
- the Relational adapter, `RuntimeBridgeRelationalSource`, which implements
  the Bridge's source contracts over `worth_relational::facade::change_source`

The Bridge depends on Relational and Signal. Neither depends on the Bridge.

Execution basis admission distinguishes atomic attempts from managed steps.
`admit_atomic_execution_basis` binds the same intent, truth observation and
Signal request lifecycle without minting a step contract or queue authority.
Atomic bases may complete, cancel, reject or be abandoned; managed safe points,
queue mutations and yielding return typed refusals. `step_contract()` therefore
returns an optional managed capability. Yielded bases retain a concrete contract
because only managed bases can enter that lifecycle.

It does not own:

- Relational truth or schema interpretation. The adapter lowers a
  `RelationalChangeReceipt`, which only Relational can mint; it never decides
  what a commit changed.
- Query operation or workflow meaning
- Signal aspect versions, scheduling, condition decisions, or compute results
- application policy outside an installed provider contract

## Stable Entry Point

Use:

```rust
use worth_runtime_bridge::facade::*;
```

The facade exposes both the standard standalone Bridge workflow and the exact
installation surfaces Query uses. Do not import implementation modules.
Standard routing, explicit controls, and replay/certification capabilities all
use this same root import. Those usage categories are documentation groupings.

## Standard Standalone Path

```rust
use worth_foundational::facade::{AspectKey, FieldKey, ScalarAspectType};
use worth_runtime_bridge::facade::{
    BridgeMappingId, BridgeMappingRegistration, CoarseRoutingMode,
    MappingSelector, RuntimeBridge, SignalInvalidationScope, SnapshotReadContract,
    TruthCommitIdentity, TruthPatchScope,
};

let bridge = RuntimeBridge::builder()
    .with_truth_source(truth_source)
    .with_truth_branch_head_source(branch_heads)
    .with_compute_sink(compute_sink)
    .register_mapping(BridgeMappingRegistration::new(
        BridgeMappingId::from_stable_name("pricing:catalog"),
        TruthPatchScope::for_entity_field(
            MappingSelector::exact("item:widget"),
            AspectKey::new("cost").expect("valid aspect key"),
            FieldKey::new("usd".to_owned()).expect("valid field key"),
        ),
        SnapshotReadContract::scalar(
            AspectKey::new("cost").expect("valid aspect key"),
            ScalarAspectType::String,
        ),
        SignalInvalidationScope::from_stable_name("order:total"),
        CoarseRoutingMode::Direct,
    ))
    .build()?;

// `commit_id` is the `u64` id of the Relational commit that carried the change.
let route = bridge.route(TruthCommitIdentity::from_relational_commit_id(commit_id))?;
let evaluation = bridge.evaluate_current(route.target())?;
let explanation = bridge.diagnostics().explain_last_route();
```

The standard path remains build, route, evaluate, and inspect.

## Installed Semantic Correspondence

Query-installed operations declare semantic dependencies using Foundational
aspect contracts, masks, Relational bindings, locality, and relevant change
kinds. Runtime construction translates each declaration into a
`BridgeSemanticDependencyCandidate` and pairs it with one or more
`BridgeSignalAspectTargetDeclaration` values.

`BridgeSemanticCorrespondenceRegistration` and the Query runtime installation
path admit:

- the exact Query runtime and installation generation
- the exact graph participation authority and adapter
- authoritative source profile and semantic precision
- one Signal graph instance
- canonical, non-empty Signal targets
- actual Signal node/aspect capabilities

Success produces `BridgeInstalledSemanticCorrespondence`. Its precision is
`Exact` or `DeclaredWidening`. Unsupported precision, ambiguity, mixed graphs,
capacity exhaustion, stale generations, and rebind requirements remain typed
non-success outcomes and mint no witness.

Runtime-local Signal slot allocation never becomes portable semantic identity.

## Conditional Lowering

The conditional installation surface uses:

- `BridgeConditionalInstallationRequest`
- `BridgeConditionalProviderSet`
- `BridgeInstalledConditionalLowering`
- `BridgeOwnedSignalRuntime`

The provider set holds volatile mechanics for typed domain conditions,
temporal wakes, on-demand triggers, dependency comparison, output comparison,
and artifact reuse. Missing or extra providers deny installation.

At execution, the Bridge obtains semantic observations from the exact snapshot,
invokes Signal’s installed conditional contract, and returns
`BridgeConditionalDecisionEvidence`. The Bridge does not reinterpret or
restamp Signal’s decision.

### Read-Only Native Observation Custody

`BridgeConditionalDecisionEvidence::retain_causal_observation()` shares the
actual immutable decision, semantic observations, admitted snapshot identity and
performed Signal invalidation observation. `BridgeConditionalCausalObservation`
retains neither the admitted snapshot reader nor the operational reentry core.
It provides no source-read, execution, continuation or disclosure permission.
The operational seed remains the only retained conditional reentry entrance.

`computed_evaluation()` borrows the same Signal `AppliedEffectReport` from that
immutable backing. It preserves the actual computed verdict, suppression reason
and comparison; `signal_output_versions()` supplies the observed before/after
versions. Passive decisions have no computed report. The
[installed comparator court](../worth-court-runtime-bridge/tests/worth_court_runtime_bridge/runtime_bridge/conditional_evaluations/mod.rs)
contrasts genuine equivalent and changed evaluations and checks original custody
through operational evidence release. An evaluation of scheduling or readiness
still describes that installed contract; it cannot establish equivalence of an
application handler's output. Application producer explanation requires its
own exact source/output association and current admission.

`BridgeSealedRuntimeAssembly::compare_exact_output` evaluates a supplied u64
baseline and candidate through a source-free, on-demand Exact contract. It creates
one fresh private Signal session, initializes the exact baseline, then compares
the candidate in that same partition. Neither caller nor provider receives the
session. Other occurrences cannot replace its state, even with equal descriptive
labels. The returned `BridgeExactOutputComparison` retains only genuine paired
computed observations; its candidate's before version must equal its baseline's
after version. The compute provider must produce each supplied version exactly.

`BridgeOutputComparisonDenial` identifies admission, baseline or candidate failure
and retains the original typed cause. Partial failure releases the private session
and returns no comparison. This is fixed scratch evaluation, not an atomic Native
publication or a rollback guarantee. The [exact-pair courts](../worth-court-runtime-bridge/tests/worth_court_runtime_bridge/runtime_bridge/conditional_evaluations/exact_pair.rs)
cover nonzero initialization, exact equivalence/change, occurrence isolation and
release, wrong baseline, candidate failure/retry, foreign owner and cancellation.
The pair supplies no Native-field or application source association by itself.

Bridge reserves the decision and observation headers before provider callbacks.
Signal funds its immutable invalidation backing at its existing post-execution
receipt-preparation boundary, preserving that boundary's typed failure posture.
Sharing an already-issued observation is infallible. Its original reservations
remain until the last corresponding share drops; no second ledger is created.
The unique performed receipt still transfers once to the delivery binder, and
reentry never reports a newly performed invalidation.

Query output-readiness delivery privately carries this actual Native observation
instead of retaining counters alone. This is an engine prerequisite: fresh
ordinary Decl/Host causal inspection remains unfinished in
[milestone 9.18.1 Phase 9](../../plans/WORTH-query/milestone-9.18.1.md#phase-9-causal-inspection-from-ordinary-application-receipts).
The [Native custody court](src/builder/tests/correspondence/conditional_compatibility/source_packet_affinity/causal_retention.rs)
checks reader release, original retention custody and the single receipt transfer.

### Native Conditional Evidence Assembly

`BridgeConditionalCausalEnvelopeRequest` carries the genuine readonly observation
and a reporting summary. `BridgeSealedRuntimeAssembly::assemble_conditional_causal_envelope`
checks the exact sealed owner before deriving references or reading evidence.
The shared envelope assembler distinguishes this source from legacy diagnostics:
legacy assembly still requires an actual retained Route record and cannot resolve
a Native observation from projected strings. Native assembly retains the same
immutable observation through the final envelope share, with no source reader,
provider contact or new performed invalidation receipt.

The Native summary binds a distinct causal-anchor identity and expected Query
observation identity. These descriptive identities grant no fresh Query authority;
matching digests cannot replace actual observation custody. Native binding counts
are separate from legacy registry lookups and external-authority references.
Original reservations continue to cover the shared observation; descriptor and
envelope allocations retain the existing lower diagnostic assembly posture.
Fresh ordinary Host inspection, metadata admission and diagnostic disclosure remain
required Phase 9 work.

## One Signal Graph

`BridgeOwnedSignalRuntime` couples one Runtime Bridge with one Signal graph for
Query conditional execution. Correspondence and lowering must target that
graph instance.

Do not create a parallel application graph for the same Query operation. If a
separate graph has genuinely independent authority, declare it as Query graph
participation and bind it explicitly.

## Authoritative Change Delivery

The Bridge accepts canonical semantic change envelopes. Each change retains:

- aspect key, identity, and contract revision
- Relational binding
- change kind and optional field path
- exact or declared-widening precision
- authoritative source and commit identity

Delivery matches this material against the installed correspondence before it
updates Signal versions. Stable names, equal numeric slots, or diagnostic
digests cannot authorize delivery.

## Rebuildable Indexes

Correspondence registries keep authoritative registrations separately from
allocation indexes. Use
`RuntimeBridge::rebuild_correspondence_allocation_index()` to verify exact
reconstruction parity.

A rebuilt index must preserve admission, target allocation, denials, and exact
counters. The index is acceleration, not authority.

## Anti-Patterns

- Using a mapping label as semantic aspect identity.
- Accepting raw Signal aspects from portable Query declarations.
- Re-deriving what a Relational commit changed from raw patch fields instead of
  lowering the change receipt Relational minted.
- Silently widening semantic change precision.
- Re-deciding Signal condition eligibility in the Bridge.
- Building a second Signal graph for the same Query runtime.
- Treating diagnostics or rebuild reports as admission authority.

## Documentation Map

Getting started:

- [`QUICKSTART.md`](./QUICKSTART.md)
- [`DAILY_WORKFLOWS.md`](./DAILY_WORKFLOWS.md)
- [`API_OVERVIEW.md`](./API_OVERVIEW.md)
- [`DIAGNOSTICS.md`](./DIAGNOSTICS.md)
- [`REFERENCE_MAP.md`](./REFERENCE_MAP.md)

Core concepts:

- [`ROUTING_AND_EVALUATION.md`](./ROUTING_AND_EVALUATION.md)
- [`BRANCHING_AND_SPECULATION.md`](./BRANCHING_AND_SPECULATION.md)
- [`WRITEBACK_AND_PROMOTION.md`](./WRITEBACK_AND_PROMOTION.md)
- [`HISTORY_AND_REPLAY.md`](./HISTORY_AND_REPLAY.md)

Advanced integration:

- [`SEMANTIC_CORRESPONDENCE_AND_CONDITIONAL_EXECUTION.md`](./SEMANTIC_CORRESPONDENCE_AND_CONDITIONAL_EXECUTION.md)
- [`RUNTIME_POLICY.md`](./RUNTIME_POLICY.md)
- [`CHANGE_STREAMS_AND_SOURCES.md`](./CHANGE_STREAMS_AND_SOURCES.md)
- [`MAPPING_CONTINUITY_AND_REMAP.md`](./MAPPING_CONTINUITY_AND_REMAP.md)
- [`CAUSAL_BUNDLES_AND_GUARANTEES.md`](./CAUSAL_BUNDLES_AND_GUARANTEES.md)
- [`HOST_ADAPTERS.md`](./HOST_ADAPTERS.md)

### Query-owned performed-source reporting

`BridgeQueryObservationReportingRequest::from_performed_source` extends the
existing descriptive, funded reporting strategy for a Query-owned observation
of a canonical source operation. Its performed-source shape differs from the
completed-query-result shape, even for otherwise equal reporting associations.
`QueryObservation` identifies the Query evidence owner/family; this source form
does not claim that a SELECT query ran. Neither form admits READ, metadata,
DiagnosticMask or rich Native materialization. Query's actual fresh Inspection
session and consuming terminal retain those responsibilities. The common Bridge
assembler reports no Native binding, evaluation or invalidation for a source-only
reference. The performed-source reporting case and three affected Bridge controls
pass. This does not qualify connected producer assembly or rich Native materialization.

### Correspondence baseline for an attached World

`RecordedRuntimeWorldBaseline` version 2 records the correspondence baseline
and its registered source's stable adapter and graph-role meaning. The port
exports an actual admitted baseline; a selected installed correspondence is a
different basis and refuses this export. Conditional declarations may be installed.
Readmission compares the recipe with the current registered source and consumes
the Signal owner's actual admitted branch basis to mint a fresh Bridge basis.
Version 1, unsupported sources and altered meaning refuse. Source profile and role
descriptions remain correlation data. Store's private Home composition supplies
the same actual Native owner and registered source; a matching caller-supplied
profile cannot construct the concrete Home stage.

## Authored conditional definition recovery

For platform composition, `BridgeConditionalRuntimeBuilder::capture_authored_definition`
captures the actual program's Signal images and Bridge's versioned, checksummed
section. That section retains conditional identities and locations, full
portable dependency meaning, declared slots and exact performed lowering claims.
Version 2 also records each provider role's protocol, version and complete
authored parameters. Executable callbacks, values, scheduling and runtime
identities stay outside these bytes. The retired providerless version refuses
with `UnsupportedVersion`.
The baseline identifies the source; definitions and claims recover from its Signal section.

`Box<BridgeConditionalRuntimeBuilder>::readmit_authored_owner` consumes the fresh
program and `BridgeAuthoredInstallationBindings`. Signal supplies each actual
cold branch; Bridge readmits its mapping and graph capabilities, restores the
recorded slots, and rebuilds branch-local dependency indexes, lowering registry
and retention ledger. Branches share the consumed program rather than cloning
its runtime. Definition bytes retain their charges; publication candidate slots
start empty. Fresh source and provider objects come from installation.

Provider owners implement `BridgeAuthoredConditionalProvider` and use the
explicit `authored_condition`, `authored_wake`, `authored_compute` and other
authored role builders. A memory-only role refuses durable capture. Retain
`BridgeFreshAuthoredBindings` from the genuine fresh program and pass the
recorded descriptions to its `providers` entry during readmission. Its installed
decoders reconstruct the recorded parameters; returning the initial program's
provider unchanged is insufficient. Additional decoder families must be
installed explicitly with `with_authored_provider_decoders`. A successor keeps
that original decoder set and obtains its executable provider from it before
publication; candidate callback objects cannot replace installation services.
Unknown families and unsupported versions return typed provider refusals.

For an empty Signal source, the same boxed builder offers
`prepare_initial_authored_source`. It captures its actual installed conditional
definitions through the same Bridge codec and retains its original program with
Signal's pending publication. `BridgeInitialSourcePublication::advance` drives
the original definition and branch frames; `try_into_published` returns pending
custody unchanged until the real branch ACK. The published handoff then consumes
fresh `BridgeAuthoredInstallationBindings` through the same cold installation
kernel. Preparation refusal returns the builder with its original Signal runtime
restored. Store-backed courts cover a refused branch step after definition ACK,
same-original retry, populated-source refusal and changed-build recomputation.
Registered no-effect refusals use Signal's concrete proof and explicit retry
port, preserving the same authored frames and builder. Ordinary observations
keep their terminal answer; retry cannot erase a pending or unresolved physical
original or publish a committed frame again.

The privately constructed `BridgeReadmittedAuthoredAssembly` owns the durable
Signal owner and exposes authored definition inspection. Cold multi-branch and
changed-build courts cover this intrinsic entry. Store-backed owner courts also
cover graceful reopen and a kill after all publications are terminal, comparing
three branches with the memory-only authored program and demanding derived
values anew under the same or a changed build. Home admits this same assembly
before World reconciliation and restores a fresh projection for every recovered
branch. Durable sibling creation inherits the source branch's authored section.
Resource and temporal runtime custody retain their later recovery boundaries.

`BridgeReadmittedAuthoredAssembly::begin_conditional_definition_publication`
prepares the successor through Signal's original durable task. It preserves
registration, allocation and performed-claim sections, reserves the new lowering
before effects, and activates it after Signal commits. Only the acting branch
changes. `with_authored_branch` lends a serving projection to its inspection;
preparation,
pending publication and a committed projection requiring readmission have typed
refusals. Resume the retained original rather than submitting another definition.

`begin_composite_conditional_definition_publication` consumes the actual Signal
binding and composing issuer's grant. It shares the same projection preparation,
Signal callback and committed-only activation as the standalone entry. The
original retains its grant across a disposed request observation; resume it with
`resume_composite_original`. The Signal advance records the attempt association.
A foreign grant refuses before the callback, and callback refusal restores the
predecessor projection. The standalone entry refuses after composite attachment.

For a mixed World publication, `prepare_conditional_definition_publication`
reserves the actual Bridge successor without running a Signal effect. For a
durable mixed open only, World asks it for `planned_leg(execution)`: a
versioned, checksummed `BridgePlannedDefinitionLeg` (Signal's planned
definition at the recorded node, the contract row and the authored provider
sources, at most 48 KiB) that World records before Native's effect. After a
kill with only Native durable, `prepare_planned_definition_publication`
prepares the same successor again through this program's installed decoders and
refuses `PlannedLegChanged` (or the ordinary identity, currentness and provider
refusals) when the program no longer reproduces the recorded leg byte for byte. The
linear `WithSignal` route checks that preparation against its admitted source,
settles Native first, then transfers it to Signal's existing original task.
`BridgeDurableDefinitionCompletion` accepts only that original's committed
Signal output and installed projection. Query publishes the generation obtained
from this completion. An accepted World open stays retained across refusal;
canceling it never invents a no-effect answer. Unresolved live publication
custody refuses Home close. Reopen restores published authored state. After an
unclean end, a Native effect without its World occurrence is retained as
recovered `ProductUnpublished` custody that the same key continues, and a Signal
effect with its recorded open is readmitted; a Signal effect with no recorded
open (damage, not a kill) refuses before service with
`WorldReadmissionDenial::OrphanSignalAssociation` (D18 has been retired). Track
C1–C3 crash-recovery cases and C5 retirement are complete; full
adversarial-oracle and Tier-3 certification runs in Track C4 / Landing 3.

Writeback execution records and replay-comparison records are process-local
diagnostics. Current enumeration returns retained entries; historical reads take
an owner-issued `BridgeWritebackDiagnosticReference`, which retains neither the
payload nor the owner. Reads distinguish `NeverRetained`,
`ExpiredUnderCountLimit` and `NotRetainedAcrossReopen`; a foreign owner refuses.
Latest-entry access names the current archive. Fresh installation starts that
archive empty and separates it from prior runtime aliases. These records never
authorize effect replay; recovery evidence comes from durable owner commits.

## Retire Home-owned Bridge custody

The concrete Native adapter's `try_retire_alias_for_request` consumes its
original local runtime alias. A foreign owner or request stop returns the same
source; independently retained snapshots keep their own Native read custody.
The retired source retains passive metadata until unbudgeted `reclaim`.

`RuntimeBridge::into_home_retirement` preflights its original concrete source
wrappers before extraction. Its advancing task retains configuration and each
original retired source. Unknown source wrappers, reader pools, continuity
sources and writeback owners refuse rather than running arbitrary supplier
cleanup. A retired Bridge is local capability retirement, not Native or Store
close evidence.

The sealed Home assembly funds its retirement storage before the final World
admission cut. Only the exact Store Home caller can prepare its producer-initial
empty Signal stop; a stopped assembly retains its original Signal and Bridge
allocations through later retirement. Nonempty operational inventories refuse
through the owner gates. This does not qualify Native physical source close.

### Native touch subscriptions and Signal custody

Build with `with_native_publications()` when Relational owns the committed
source. A settled Native publication supplies its original stream position
and touch graph to Bridge. `BridgeLiveTouchScope::WholeBranch` follows the
selected authoring branch. `BridgeLiveTouchScope::Scoped` accepts Native
entity, kind, aspect, or relation-membership interests. A matching commit
enqueues a delivery and advances the consumer's wake generation. Live
settlement notices can arrive out of order. Advance a resumable cursor through
the ordered observation API.

`CommitTouchInterest::EntityKind` matches entity lifecycle changes and field
revisions on entity or struct fields. Standalone opaque, reference, and other
non-field aspect edits emit aspect revisions.

Use `latest_touch_position` to capture a starting cursor,
`observe_scoped_touches_after` for a metered page through an optional position
ceiling, and `subscribe_scoped_publications` to replay and then follow matching
commits. The live window covers the most recent 1,024 Native publication
positions. An expired cursor produces `window_gap` on observation and a
terminal `RefreshRequired` delivery on subscription. Re-establish the
consumer's state from an admitted snapshot before opening a new subscription.
Delivery-buffer overflow is reported separately by the delivery window.

A serving Home's ordinary Bridge uses the Signal custody of its installed
conditional assembly. Scoped recipe attachments use disposable Signal
projection graphs within that custody. This keeps their interned scopes
reclaimable on replacement or release and keeps per-view storage budgets
meaningful. The Native feed lowers matching changes to the recipe's exact
entity, aspect, field and adjacency paths before waking live consumers.
Recipe handles are weak with respect to the Home. Equal output retains the
settled payload and cuts off downstream recomputation.

Live notices carry publication coordinates. Query requests still admit fresh
principal and capability authority before disclosing rows or workflow marks.
