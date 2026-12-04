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

## Churn replay

The committed list contains 306 historical commits. The live horizontal
partition reuses a median of **0 lines**, with **198/306** full recompiles
(**64.71%**). The projected ruled partition reuses a median of **0 lines**,
with **194/306** full recompiles (**63.40%**). The issue's acceptance requires
more than **162,027 lines** and fewer than **47%** full recompiles. Both
thresholds remain open.

The projection retains each existing substrate crate and its physical
dependencies. It groups the legacy modules by the ruled destination, maps
historical Rust paths through live ownership or location, and conservatively
charges a retired layer manifest to all projected domains. It counts source
lines reusable outside the reverse closure and assumes every remaining
upward reference is removed. Kernel and runtime edits still reach all eleven
non-substrate domains through downward dependencies. Step 4B must shrink
that reach as it transfers ownership. A crate move that only eliminates the
measured upward references would produce the projected miss above.

```sh
python3 scripts/query_split/module_coupling.py domains workspaces/worth-query/crates \
    plans/query-split/execution-domains/domain-order.json \
    --out /tmp/execution-coupling.json --edges-out /tmp/execution-directions.json
python3 scripts/query_split/churn_replay.py score \
    --domain-order plans/query-split/execution-domains/domain-order.json \
    plans/query-split/execution-domains/churn-commits.txt --out /tmp/execution-projection
```
