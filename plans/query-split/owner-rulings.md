# Step 4 execution domain owner rulings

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
