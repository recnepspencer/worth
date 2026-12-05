# Step 4 execution domain owner rulings

The [whole attempt, World, and sessions plan](whole-world-and-sessions-plan.md)
records the approved target, superseding the earlier placement comparisons.

Measured at `ec9726a2a9` after K1–K6. Counts are distinct production source-file
and resolved defining-item pairs, including function and module references.
The merged graph has 38 upward domain edges carrying 1,668 references
(1,512 type references). The largest primary-graph component spans 57 of
95 modules. The [domain baseline](execution-domains/coupling-baseline.json)
records the current upward inventory.

| Directed pair | Post-K1–K6 first → second / second → first | Step 4A first → second / second → first |
|---|---:|---:|
| Kernel / outputs | 144 / 851 | 144 / 847 |
| Kernel / invariants | 64 / 344 | 64 / 344 |
| Outputs / invariants | 62 / 129 | 62 / 129 |
| Read / outputs | 12 / 129 | 11 / 129 |
| Kernel / authorization | 96 / 94 | 96 / 94 |
| Product / composition | 29 / 290 | 29 / 290 |

The large component warrants the Step 4A and Step 4B division. Step 4A
records the rulings, assigns the ordered-index adapter to read and the
unplaced runner to kernel, and lands the inbound publication and forwarding
changes below. Step 4B implements the remaining transfers and owns the
compile reuse gate before Step 5.

## Kernel and outputs

Keep separate owners. K2
carries publication changes from the kernel to the output owner, which
maintains invalidation and decides output settlement. Move the native
fact payload and its canonical representation from checkpoint custody to the
kernel fact owner. Keep checkpoint encoding and settlement identities with
outputs. Move uses of output checkpoint codecs and settlement observations
out of attempt/provider recovery into the owner responsible for output
reconstruction. Kernel publication continues to carry the native change and
ownership of the original commit.

## Kernel and invariants

Keep separate owners.
K3 remains the pre-effect evaluation boundary. The kernel's operation-body owner
constructs the write target from observed entity identity, candidate
qualification and the exact operation admission identity. Replace
`OperationMutationTargetPort` with that concrete target and keep write
authority checks at construction. Invariants retain projection construction,
native evaluation and predecessor observation. Composition selects the
invariant evaluator with the existing K3 contract.

## Outputs and invariants

Keep separate owners.
Outputs own settlement identity and freshness. Move `ConsumedOutputEvidence`,
`EvidenceView`, `ObservedOutputCandidate` and
`SelectedPendingConsumedOutput` with the output producer's custody and
readmission logic. Invariants consume the checked evidence after the output
owner selects a settlement. Keep invariant denial construction with the
projection that decides it. Move computation call budgets and sequence
vocabulary into the request computation owner used by both sides.

## Read and outputs

Keep separate owners. Ordinary
reading accepts the retained source and the selected basis. Outputs own
`OriginalSettledProducerObservation` and the producer observation accessors.
Move producer-bound source observation and predecessor lookup above the
ordinary read entry. Pass the captured query parameters and the read-owned
source expectation down from the output owner. Keep output refusal projection
at the output demand boundary. The branchless computation runner belongs
with kernel execution and takes a product-runtime phase explicitly. Step 4A
routes Host through the existing kernel-owned function via the Home integration
audience. The stock ordered-index adapter shares the read domain's checked
managed-index source and refinement contract.

## Kernel and authorization

Keep separate owners.
Authorization decides operation admission, constructs retained authorization
facts and owns the currentness and principal dependencies. The kernel
request context owns `WorthQueryOperationScopeBinding` and borrows the
exact operation admission identity with the bound request. Authorization
retains ownership and issuance of `WorthQueryAdmittedApplicationOperation`,
including its typed principal, admission proof and revalidation. Re-home authorization
observation and refresh operations from attempt/provider code with the
authorization registry. Compose revalidation before commit admission at
the existing authorized entry.

## Product and composition

Keep separate owners.
The product owner selects and advances the exact World reference.
Composition supplies the World branch and observation capabilities and
the selected request. Re-home branch history walk, reference move admission
and branch catalog denials with the product branch lifecycle. Inject the
World capabilities into these operations at composition. Move concrete
Home/schema acquisition and installed program lookup above the product
entry. Borrow the commit pulse directly from the product runtime.

For signed inbound completion, composition owns the schema-typed mutation
mapping. Aftermath owns admitted occurrence custody, publication sequencing,
and verification of the atomic marker. The `InboundCompletionPublisher`
contract takes the accepted branch, request phase, scope and occurrence
through `InboundCompletionRequest` and returns the existing typed publication
outcome. Composition selects the mapping for the source operation bound at
installation. Aftermath can verify the resulting commit against the exact
accepted marker.

## Step 4A evidence

The upward inventory drops from 38 edges carrying 1,668 references to 37
edges carrying 1,621 references. Ordered-index ownership eliminates the 44
substrate-to-read references. The unplaced runner and commit pulse changes
remove the forwarding files. The outer runtime's commit-pulse audience now
borrows `product_runtime().commit_pulse()`. Host's ordinary compute and
observation entry points keep their existing contracts.

Publication binds the typed mapper only after the verifier has passed its
schema, operation, protocol and duplicate checks. The aftermath registry owns
the route and makes it visible after the mapper is bound. Publication lends the
accepted request to composition, which selects the mapper by the exact
source operation and releases the mapping lock before calling it. The branch
commit lane still releases before the mutation acquires its own lane.
Recovery and partial-publication handling keep the existing outcomes and
marker checks. The duplicate-installation court verifies that a refused
registration cannot replace the original mapper.

## Step 4B ownership slice

Request context owns the descriptive operation-scope binding and decision
reuse witness. The authorization issuer describes the scope from the same
runtime, schema, principal and scope inputs after admitting the operation.
The binding creates no admission authority. The previous scope-binding
port is removed.

Output lineage owns consumed-output evidence, pending dependency selection
and the observed availability candidate. Invariant projection consumes
these values through the output owner. Native preflight denials convert to
the existing consumed-output stop at its contract owner. Settlement-specific
denials convert at the invalidation owner. The match arms and their typed
causes stay the same. Four proof-mirror ranges record the new qualified type
paths.

Live delivery owns the provider's commit-causality methods. Product
publication prepares settled adoption from the unpublished owner custody
and the existing binding. Recovery callers use that operation directly.
Contracts shed their unused diagnostics and layout dependencies, and runtime
sheds its unused diagnostics dependency.

The order assigns legacy primary-session commit and read registration to the
kernel and keeps the physical runtime's own provider-session modules in
substrate. Query export assembly and the remaining outer forwarding are
composition. Other explicit assignments follow component selection, product
retirement and output postcondition custody. The map retains old source
prefixes for historical paths to the relocated binding, output evidence and
commit-causality modules. These prefixes are input to replay only.

The slice reduces upward coupling from 37 edges and 1,621 references to
36 edges and 1,435 references. Type references fall from 1,466 to 1,294.
Kernel-originating references fall from 899 to 763. Each retained edge
is at or below its earlier ceiling.

| Remaining upward edge | References |
|---|---:|
| aftermath → composition | 13 |
| aftermath → product | 5 |
| authorization → composition | 51 |
| authorization → governance | 26 |
| authorization → invariants | 6 |
| authorization → product | 10 |
| authorization → read | 9 |
| authorization → workflow | 37 |
| conditional → composition | 7 |
| conditional → product | 4 |
| governance → composition | 17 |
| governance → product | 1 |
| kernel → aftermath | 117 |
| kernel → authorization | 82 |
| kernel → composition | 119 |
| kernel → conditional | 9 |
| kernel → governance | 22 |
| kernel → invariants | 62 |
| kernel → outputs | 123 |
| kernel → product | 72 |
| kernel → read | 91 |
| kernel → workflow | 66 |
| outputs → aftermath | 2 |
| outputs → composition | 107 |
| outputs → conditional | 23 |
| outputs → invariants | 21 |
| outputs → product | 53 |
| product → composition | 29 |
| read → composition | 131 |
| read → invariants | 18 |
| read → outputs | 11 |
| read → product | 51 |
| substrate → composition | 1 |
| substrate → kernel | 1 |
| workflow → composition | 31 |
| workflow → product | 7 |

## Churn replay

The same frozen 306 commits are replayed against both ruled partitions.

| Partition | Median reusable production lines | Full recompiles | Full-recompile rate |
|---|---:|---:|---:|
| Step 4A horizontal Cargo partition | 0 | 198 / 306 | 64.71% |
| Step 4A projected domains | 0 | 194 / 306 | 63.40% |
| Step 4B ownership slice, projected domains | 0 | 192 / 306 | 62.75% |
| #773 acceptance | > 162,027 | ≤ 143 / 306 | < 47% |

The projection retains the surviving Cargo dependencies between substrate
packages and all resolved downward references. Retired layer manifests
still charge every projected domain. Reuse is conditional on removing every
remaining upward reference. The scorer and commit list are unchanged.

Kernel and runtime edits still reach all eleven non-substrate domains.
Runtime directly needs layout for invariant validation and record selection,
naming for typed output-name refusal, and obligations for managed-run and
recovery custody. The runtime's concrete World and provider session paths
still share that compile unit with phase and denial vocabulary. The kernel
still combines fact and request contracts with attempt and commit coordination.
The next topology cut must split those owners and preserve the direct
dependency closure of the pieces that remain. Moving only the crates or
only reassigning the feature-owned modules does not clear the median gate.

Both churn thresholds and the zero-upward-coupling gate remain open.
Step 5 stays blocked.

```sh
python3 scripts/query_split/module_coupling.py domains workspaces/worth-query/crates \
    plans/query-split/execution-domains/domain-order.json \
    --out /tmp/execution-coupling.json --edges-out /tmp/execution-directions.json
python3 scripts/query_split/churn_replay.py score \
    --domain-order plans/query-split/execution-domains/domain-order.json \
    plans/query-split/execution-domains/churn-commits.txt --out /tmp/execution-projection
```

## Runtime dependency cuts toward Step 4B2

Execution foundation owns the installed naming catalog and typed naming
refusals that span layout, commit execution, and denial reporting. Layout
still binds lowered schemes to the exact installed record kinds. Naming
execution still owns birth planning, read admission, and commit wiring. The
runtime and layout crates each shed their dependency on naming execution.

The read owner binds the exact installed layout when it creates a native
read source. A managed session and its prepared pin keep that layout in the
same custody as the admitted binding and native source. The runtime compiles
against the layout type parameter. The Query callers supply the concrete
installed layout. Record-selection refusals also move to execution foundation,
and candidate failure reporting receives the installed field names from the
validation caller when Native reports a unique-key collision. Runtime sheds
its Cargo dependency on layout.

The primary graph and its retained integration handle expose the same internal
operations through their owners. Their two forwarding traits are removed.
The pin and session checks still compare the same snapshot, basis, binding,
and completion identities.

| Frozen 306-commit projection | Median reusable lines | Full recompiles | Upward edges | Upward references |
| --- | ---: | ---: | ---: | ---: |
| Merged PR #880 | 0 | 192 / 306 (62.75%) | 36 | 1,435 |
| Runtime dependency cuts | 0 | 192 / 306 (62.75%) | 35 | 1,431 |
| Step 4 acceptance | > 162,027 | ≤ 143 / 306 | 0 | 0 |

Managed execution still couples durable run and provider-session state to
the World lease. Output settlement refers to the provider's committed
application and postcommit currentness types. Those links need real owner
cuts before lifting the engine can clear the replay gates. The existing
projection still reaches all eleven domains on kernel or runtime edits.
Step 4B2 and Step 5 remain open.

The cross-crate re-export ceiling (F6) drops from 2,399 to 2,395.
The split public inventory loses one entry. The other F ceilings and
the downcast inventory retain their previous counts.

| Remaining upward edge | References |
| --- | ---: |
| aftermath → composition | 13 |
| aftermath → product | 5 |
| authorization → composition | 51 |
| authorization → governance | 26 |
| authorization → invariants | 6 |
| authorization → product | 10 |
| authorization → read | 9 |
| authorization → workflow | 37 |
| conditional → composition | 7 |
| conditional → product | 4 |
| governance → composition | 17 |
| governance → product | 1 |
| kernel → aftermath | 117 |
| kernel → authorization | 82 |
| kernel → composition | 119 |
| kernel → conditional | 9 |
| kernel → governance | 22 |
| kernel → invariants | 62 |
| kernel → outputs | 122 |
| kernel → product | 72 |
| kernel → read | 89 |
| kernel → workflow | 66 |
| outputs → aftermath | 2 |
| outputs → composition | 107 |
| outputs → conditional | 23 |
| outputs → invariants | 21 |
| outputs → product | 53 |
| product → composition | 29 |
| read → composition | 131 |
| read → invariants | 18 |
| read → outputs | 11 |
| read → product | 51 |
| substrate → composition | 1 |
| workflow → composition | 31 |
| workflow → product | 7 |

## Step 4B2 marginal dependency replay

Measured against local checkpoint 97f2534696 with the in-progress denial
extraction in the worktree. The frozen replay has 306 commits. Live source
has 35 upward edges and 1,231 references. It reuses a median of zero
production lines and recompiles all domains in 192 commits.

The calculation retains placement, line weights, historical edit attribution
and all eight substrate manifest relationships. It replays every commit for
each counterfactual. The replay evaluates downward dependencies after assuming
all upward references are resolved. The source and replay inputs are unchanged.

### Downward package cuts

The six required relationships appear first, in greedy order with exact
lookahead over their remaining subsets. The other four rank by baseline
full recompiles freed, then median gain, then the effect of adding each to
the six. Caller counts are distinct source files per relationship. Locations
identify representative definitions. The final column names the owner changes
to investigate. Each measured gain requires eliminating the entire
relationship and is conditional on the graph model.

| Relationship | References / caller files / defining items | Representative definition | Full commits freed / median gain alone | Full commits freed / median gain in sequence | Ownership work |
| --- | ---: | --- | ---: | ---: | --- |
| authorization → kernel | 104 / 69 / 28 | [AdmittedOperationExecutionPort:58](../../workspaces/worth-query/crates/worth-query-execution-attempt/src/ports/admitted_operation_port.rs#L58) | 89 / 28,686 | 89 / 28,686 | Issue admission in authorization. Bind the existing execution boundary at the caller and pass only checked preconditions into the attempt. |
| read → kernel | 530 / 317 / 78 | [ObservedSourceInternalPort:127](../../workspaces/worth-query/crates/worth-query-execution-lineage/src/ports/invariant_and_source_internal_port.rs#L127) | 0 / 0 | 0 / 75,235 | Keep source acquisition and watch scheduling with their owners. Carry retained observations into read projection without provider or attempt custody. |
| outputs → read | 112 / 69 / 37 | [SourceQueryReaderAccess:45](../../workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/output_source_observation.rs#L45) | 0 / 0 | 0 / 0 | Supply captured query parameters and the selected observation at composition. Keep predecessor lookup with its owner. |
| outputs → kernel | 852 / 434 / 159 | [FactPayload:30](../../workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/application_attempt/fact/payload.rs#L30) | 0 / 0 | 0 / 29,254 | Keep provider commit custody with the provider. Pass stable native fact vocabulary and the existing K2 publication evidence into settlement. |
| outputs → authorization | 10 / 6 / 7 | [BorrowedReadOperationAdmission:30](../../workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/admission/borrowed_read.rs#L30) | 0 / 0 | 2 / 0 | Issue the selected permission before calling outputs. Pass the admitted observation and keep authorization denials at entry. |
| read → naming | 6 / 5 / 4 | [ObservedEntityNames:33](../../workspaces/worth-query/crates/worth-query-execution-naming/src/admission/observed.rs#L33) | 0 / 0 | 0 / 75,235 | Keep minting and index admission in naming. Supply the issued name observation and its exact membership dependencies to read projection. |
| kernel → runtime | 683 / 307 / 135 | [WorthQueryExecutionRuntime:21](../../workspaces/worth-query/crates/worth-query-execution-runtime/src/domain_computation/execution_runtime/runtime_root.rs#L21) | 17 / 0 | 17 / 0 with the six | Keep the advancement and checked identity vocabulary below attempt. Move World and managed-execution coordination to the selected owner. |
| kernel → layout | 73 / 69 / 9 | [WorthQueryPrimaryGraphLayout:96](../../workspaces/worth-query/crates/worth-query-execution-layout/src/schema_layout.rs#L96) | 10 / 0 | 10 / 0 with the six | Resolve layout at installation. Pass only installed bindings to kernel operations that use them. |
| kernel → naming | 29 / 12 / 13 | [ExecutionNameReader:27](../../workspaces/worth-query/crates/worth-query-execution-naming/src/tracked_resolution/reader.rs#L27) | 9 / 0 | 0 / 0 with the six | Issue tracked name observations in naming. Pass checked identity and retained evidence into fact validation. |
| authorization → runtime | 91 / 65 / 15 | [WorthQueryManagedGraphWorkSession:78](../../workspaces/worth-query/crates/worth-query-execution-runtime/src/domain_computation/provider_session/graph_obligation/session.rs#L78) | 0 / 0 | 37 / 0 with the six | Borrow checked session identity and selected observations. Keep managed graph-work session progression in its execution owner. |

The exact search over the 100 downward relationships finds six as the
minimum package-cut count for more than 180,000 median reusable lines and at
most 135 full recompiles. Deleting the six modeled relationships yields
208,410 median reusable lines and 101 full recompiles. Their 1,614
references span 276 distinct defining items and module targets. All 7,149
indexed hub items and module targets have zero standalone gain on both
metrics. The graph needs multiple supporting references to disappear
together before replay reach changes.

Allowing a cut at one defining item or module at a time, the exact minimum
for the stronger replay targets is 168 such cuts across the full graph.
The model finds at most ten cuts infeasible even when it can choose different
package relationships. Under a separate refactor model that can address
every reference incident to a caller or defining file in one edit, the six
specified relationships still require a minimum of 166 files. This bound
applies to endpoint-local edits. A shared contract or a whole-module move can
cover multiple endpoints and requires a new source-backed model.

### Upward reference clusters

The ten largest relationships account for 853 of 1,231 references (69.3%).
The reference count is the number to remove from the named relationship,
with the actual delta to be remeasured after the replacements are resolved.

| Relationship | References / caller files | Representative definition | Ownership work |
| --- | ---: | --- | --- |
| kernel → aftermath | 116 / 70 | [WorthQueryPendingAftermathCausality:11](../../workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/application_aftermath/causal_fact.rs#L11) | Use K2 writer-registration and publication loans for aftermath staging, outbox recording and correction custody. |
| kernel → outputs | 113 / 61 | [RecordedSettlementIdentity:10](../../workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/output_lineage/settlement_identity.rs#L10) | Keep settlement and invalidation custody with outputs. Send exact publication facts through the existing K2 loan. |
| kernel → composition | 103 / 63 | [WorthQueryPrimaryGraphApplicationRuntime:158](../../workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_runtime/mod.rs#L158) | Move the full-application calls to their existing composition entrance. Give each kernel phase the owner handles it uses. |
| kernel → read | 89 / 42 | [ApplicationQueryNativeAccess:11](../../workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/native_access.rs#L11) | Keep read acquisition and result projection with read. Pass captured selector and native fact evidence to the attempt. |
| read → composition | 86 / 85 | [WorthQueryPrimaryGraphApplicationRuntime:158](../../workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_runtime/mod.rs#L158) | Keep application entry in composition. Bind read-owned schema, provider and selected basis before calling read. |
| kernel → authorization | 82 / 45 | [WorthQueryAdmittedApplicationOperation:69](../../workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/authorization/operation_admission.rs#L69) | Keep authorization issuance and revalidation with authorization. Carry its exact checked admission identity through the K5 request binding. |
| outputs → composition | 78 / 78 | [WorthQueryPrimaryGraphApplicationRuntime:158](../../workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_runtime/mod.rs#L158) | Select producer and source at composition. Borrow the existing output owner and admitted observation for output settlement. |
| kernel → product | 72 / 57 | [WorthQuerySelectedProductOperation:22](../../workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/product_operation/context.rs#L22) | Select the World occurrence before attempt entry. Pass the exact retained observation, scope and execution phase required by that lane. |
| kernel → workflow | 66 / 22 | [LocalActionSettlementProof:9](../../workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/application_attempt/workflow_transition_program/operation/local_settlement.rs#L9) | Keep workflow settlement and recovery in workflow. Feed the existing typed commit plan through its specialization boundary. |
| outputs → product | 48 / 46 | [WorthQuerySelectedProductOperation:22](../../workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/product_operation/context.rs#L22) | Select the product occurrence at entry and pass the exact source expectation, lease or publication evidence to the output owner. |

These results establish the fixed-placement replay bounds. A passing
source-backed placement covering the remaining upward references is still
required before implementing the refactor.

### Constrained module placement and replay frontier

The full 6,950-module graph, including 2,303 modules in the replay hubs,
condenses to 5,063 strongly connected components. Weighted feedback counts
below measure distinct references per directed module arc. The bound is for
an acyclic ordering of individual modules. A package can retain internal
cycles, so these counts do not add to the package edit budget.

| Component modules | Largest owners | Internal references | Minimum feedback weight |
| ---: | --- | ---: | ---: |
| 468 | outputs 210, kernel 136, read 60 | 2,886 | 301 |
| 432 | read 159, outputs 119, kernel 61 | 2,384 | 290 |
| 282 | kernel 131, workflow 84, authorization 35 | 1,554 | 221 |
| 150 | substrate 150 | 979 | 120 |

The optimizer evaluated seven ownership profiles over all 306 commits. The
profiles promote either the commit path, the attempt engine, or all remaining
attempt, provider and handler modules, with additional profiles extracting
product World and session custody from runtime. Explicit feature ownership
stays in place. Every point pays for all upward references and the complete
support of each selected downward package cut. The optimization maximizes
median reusable lines, then minimizes full recompiles and reference cost
within the budget. Reference cost omits the work of moving modules and
replacing their caller paths. The scores assume real code removes the
selected dependencies without introducing additional ones.

| Reference budget | Best placement evaluated | Charged references | Full recompiles | Median reusable lines |
| ---: | --- | ---: | ---: | ---: |
| 50, 150, 300, 600 | No evaluated profile can clear upward references | — | — | — |
| 1,231 | Existing eleven domains and runtime | 1,231 | 192 / 306 (62.75%) | 0 |
| 1,800 | Attempt engine above the specialized domains | 1,795 | 143 / 306 (46.73%) | 174,476 |
| 1,850 with the three requested cuts fixed | Attempt engine above the specialized domains | 1,835 | 143 / 306 (46.73%) | 210,872 |
| 2,400 | Attempt engine above the specialized domains | 2,389 | 143 / 306 (46.73%) | 327,801 |
| 3,600 | Whole attempt, product World, and session split | 3,592 | 37 / 306 (12.09%) | 372,084 |

The zero-edge oracle holds the historical path attribution and module line
weights of each placement fixed and removes every cross-package relationship.
The existing eleven domains reach 426,688 median reusable lines. The
attempt-engine split reaches 442,150.5. The whole attempt and separated
World/session split reaches 460,862.5. All three retain six full recompiles
from the frozen path attribution.

The 1,835-reference comparison constrains the three originally requested cuts. Keep fact,
observation, and other kernel vocabulary in place. Promote provider execution
and binding, commit planning and authorization binding, effect-program
and handler orchestration, and provider commit preparation and recovery.
The placement alone leaves 1,612 upward references. The thirteen additional
relationships in this modeled profile include the requested read-to-naming,
outputs-to-authorization, and outputs-to-read cuts. The other cuts are
aftermath to authorization, outputs, and layout, conditional to
authorization, invariants, outputs, and read, kernel to layout and naming,
and outputs to layout. The branch can adopt the order after replacing the
dependencies with the actual narrower code boundaries.

The first source checkpoint keeps Home maintenance on the operation-local
retirement denial contract and maps refusals at Home composition. The
retained request lifetime moves to the request runtime. Admission still
issues it, and output settlement still checks it before publication and
again under World currentness. The comparator owns the retained fact
observation and derives movement from the same exact equality check.

Live measurements are 34 upward edges and 1,224 references. Median reuse
is zero and full recompiles remain 192 of 306. Read-to-naming falls from
six to five references after the shared name-read denial moves to the
foundation. Outputs-to-authorization falls from ten to seven references
when the read owner constructs its borrowed admission. Outputs-to-read
still carries 112 references.
