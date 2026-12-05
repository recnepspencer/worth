# `worth-runtime-world`

Runtime World owns product branches and coordinated publication
across real Relational and Signal owners. Bridge owns their installed semantic
correspondence; component owners retain their own mutation, settlement and basis
authority. The public import surface is `worth_runtime_world::facade`.

Construct a World with all five required inputs: the Bridge correspondence port,
Relational services, generic Signal services, installed `RuntimeWorldBudgets`, and
an explicit `RuntimeWorldClock`. Bind Bridge correspondence to the actual Signal
graph before sealing that graph's owner services. Bootstrap explicitly from the
three owners' admitted bases; construction does not create an ambient product head.

The [executable example](examples/runtime_world_publication.rs) contains the full
public construction and lifecycle, including its real schema and correspondence
declarations. Run it with:

```sh
cargo run -p worth-runtime-world --example runtime_world_publication
cargo test -p worth-runtime-world --example runtime_world_publication
```

The example gives its worker an explicit 4 MiB stack for unoptimized component
construction on Windows. It executes bootstrap, a successful Relational-only
publication, a stale prepared attempt, and a retained partial followed by cleanup.
Its Cargo declaration uses `test = true` and `harness = false`, so package tests
execute the real workflow.

`RuntimeWorldOwner<D, I, E, Ctx, T>` is non-cloneable. Its cloneable ports are weak
access to the live owner, not independent owners. Observation, branch, lifecycle,
inspection and recovery ports do not expose the Signal generic bundle;
`RuntimeWorldPublicationPort<D, I, E, Ctx, T>` preserves it. Event and context
types need not implement `Clone` or `Default`.

Publication starts with a complete `ProductBranchObservation`. Use
`prepare_without_signal` for a Relational-only intent, or `prepare_with_signal`
for Signal-only/combined work. Their prepared types cannot be exchanged.
`execute_with_signal` accepts the real Signal transaction callback. No
application callback runs after the final product comparison cutoff.

Handle every `RuntimeWorldPublicationOutcome`:

- `Performed`: the product CAS installed the exact successor. Borrow the
  canonical component results and consume the linear delivery once.
- `NoEffect`: neither component nor product moved. Correct the denied intent or
  acquire an appropriate fresh observation before preparing a new attempt.
- `ProductUnpublished`: named component effects exist but the product head did
  not move. Preserve the returned evidence and use explicit recovery/cleanup;
  it does not authorize a product commit or sibling continuation.

Keep the World owner and component roots alive while using their ports. Explicit
close fences new work, reports outstanding observations and retained records, and
returns any owner-created component retirement work. Drop caller observations and
results, then the closed World state before checking final component lease release.
World close does not close component owners.

Composite owners can first call
`owner.try_preflight_close_admission(original_request)` to observe those same
bootstrap, operation, close, custody and durable-medium gates without allocating
a close task or traversing history. All guards release before it returns;
supplier preflight belongs after that return. Final preparation reacquires the
same gates and validates its actual history frontier. It funds the original
close-task allocation before construction, with the grant retained by that task.
Task allocation refusal is `RuntimeWorldCloseDenial::Execution`; existing
`Stopped` observations retain their original meaning.

For a short composite-owner preparation cut,
`owner.try_prepare_close_admission(original_request)` returns a borrowed
`RuntimeWorldPreCloseAdmission`. It performs the same final checks used by
ordinary close and holds the existing bootstrap, operation and close gates.
Dropping it preserves Open; `begin()` installs the same prepared close task and
releases the gates infallibly. Keep only narrow, try-only owner metadata work
inside that interval. Perform no I/O, allocation or supplier callbacks there.
After another owner's reversible stop succeeds, introduce no fallible step
before World `begin`; later interruption retains Closing custody. This primitive
does not implement Bridge/Store retirement or full owning Home close.

See [history](COMPOSITE_HISTORY.md), [publication](COORDINATED_PUBLICATION.md),
and [retention/recovery](RETENTION_AND_RECOVERY.md) for exact contracts.

## Create a branch from retained component truth

Call `world.branch_port().admit_retained_branch_source(&observation)` with the
original retained `ProductBranchObservation`, then consume the returned source
with `create_product_branch_from_retained_source(execution, source, intent,
cancellation)`. Supply `ForkExact` destinations for both Relational and Signal.
The new branch owns independent component forks at the old source. Source-head
movement is permitted; source retirement or incarnation replacement refuses.

This process-local profile requires a memory-only Native owner and Signal's
original exact source still to be available and current. A changed Signal
source refuses; it is never replaced with a newer component. When a later leg
refuses after a real fork, retain the returned `ProductUnpublished` owner and
release its effects through the recovery port, then perform the returned
component retirement work. Application permissions and model selection remain
separate from component creation.

## Exact retained product history

World owns catalog reads, metering and retention. The immutable parent and
reachability algorithms live in
[`worth-runtime-world-history-dag`](../worth-runtime-world-history-dag/README.md).
Import `CommitParentEdge` and `MergeParentsDenial` from that crate's facade
when using them with World results.

`observation_port().open_exact_product_history(execution, &observation)` retains
that genuine product occurrence. `prepare_exact_product_history_page` follows
one authoritative parent step and retains its exact component bases, including
inherited fork ancestry. It reads no current head or reconstructed historical
branch generation. Missing/retired raw parents return a typed history gap;
exact pages never substitute retirement splices for missing raw commits.
`select_product_branch_ancestor` likewise requires the complete raw-parent path.
The explicit `select_retained_product_branch_ancestor` selector can instead follow
owner-recorded splices to prove ancestry between retained endpoints. It discloses
no retired contents and grants no exact-history page. Both selectors retain the
source under the original request and bound the visited ancestry positions;
`parent_links_followed` counts the selected raw or retained edges separately.

Accept the prepared page through its originating cursor to receive `(page,
successor)` under the stored original request. The original cursor stays intact
until the composition owner installs the complete successor state. Drop a staged
page or uninstalled successor to decline advancement. Opening performs one catalog
admission; each page inspects one product-parent step with constant additional
position storage. Opening and new retained positions reserve memory through the
original request's effective serial or ancestor context before allocation;
the actual retained owners keep those reservations until final drop.
Pages, cursors and their pinned source observations release
their genuine history/component custody on drop. Component publication evidence
distinguishes new native changes from `RetainExact` reuse; this owner does not
invent a native event for every product occurrence. See the
[exact history courts](../worth-court-runtime-world/tests/worth_court_runtime_world/runtime_world/court/exact_history/mod.rs).
The declared application history query and fresh disclosure are available through
[Query Host](../../workspaces/worth-query/docs/capabilities/record-and-aspect-history.md).

## Owned async source binding

`RuntimeWorldOwner::admit_managed_owned_async_request` first checks the World owner and
the exact retained Bridge source observation. It derives the source commit from
that admitted Relational observation's immutable reference target. A populated
fork may have branch truth version zero while still selecting a committed source;
branch versions and global issuance counters never substitute for that commit.
Sibling publication and discarded prepared occurrences do not move this binding.

An empty target returns `RuntimeWorldOwnedAsyncRequestAdmissionDenial::NoCommittedSource`
before Signal request admission. Revalidation has the corresponding
`RuntimeWorldOwnedAsyncManagedRevalidationDenial::NoCommittedSource`; refusal keeps the
original request available for completion or retirement. Bridge and Signal own
the remaining lifecycle, including exact-request completion, timeout/retry and
cleanup. The grouped
[owned async court](../worth-court-runtime-world/tests/worth_court_runtime_world/runtime_world/owned_async/mod.rs) exercises
the native reference equality, empty/committed twins and active-request release.
The returned managed admission preserves genuine Bridge custody, including
post-admission refusal. The application resource entry uses its own installed
provider and fresh action/disclosure contract through
[Query Host](../../workspaces/worth-query/docs/capabilities/application-resources.md).

`admit_unqueued_owned_async_request` is the custody-preserving internal engine
route. It applies the same exact World source validation and returns the genuine
Bridge custodian even when its later descriptive handoff refuses. Queue mode
comes from the installed declaration; queued declarations cannot enter this door.
Initial supersession retains and retires the displaced timeout, while the created
request keeps its own timeout. This lower route grants no application permission.

For a read-only source, `admit_unqueued_owned_async_request_at_branch_head`
selects the genuine observed head snapshot through the same World/Relational
affinity checks. Its retained `BranchHead` basis carries no commit identity or
claim of fresh currentness. The UI presentation backend uses this posture because
it owns no product writes. It cannot substitute for an authoritative committed
source; the committed entrance still refuses an empty target.

Queued Bridge declarations may opt into `with_process_local_retention` before
installation. The genuine installed Signal descriptor selects this posture;
legacy producers retain their existing policy. Exact release requires a terminal
occurrence, an empty queue, no pending retry/wake cleanup, and the genuine commit
owner for fulfillment. A refusal returns both custodians; success returns released
evidence without a live request capability. Exact predecessor, retry, denial and
retired-wake disposal uses the existing retention owners and omission summaries,
leaving other producers untouched. Fulfilled process-local requests release their
completion first and enter again through fresh Start rather than revalidation.
A pending retry can be explicitly aborted before due through its genuine
custodian, retiring that exact backoff without advancing the clock; its actual
schedule and retirement evidence remain in a fixed released slot.
The stored occurrence enforces this custody protocol: raw Native timeout, retry
and revalidation entrances refuse ProcessLocal occurrences before effects.
Legacy queued occurrences keep their original behavior. Releasing a predecessor
preserves the generation charge selected by its genuine current custodian,
including pending retries hidden by a newer same-node index entry.
These operations do not supply Query provider storage, authorization or restart.

World owns the three attached-Home journal grammars through an owner-neutral
medium; Store owns physical publication and Home lifecycle. World artifact v3
requires Native's recorded predecessor plus Signal's owner-proven InitialEmpty
recipe and Bridge's versioned uninstalled baseline. Older World artifacts
refuse. The attached Relational-only publication path opens original custody
before Native preparation, preallocates its occurrence destination, then fills
it from the original settled Native evidence. Actual journal selection precedes
the same product cell's live movement. Pending publication retains the original
ready attempt and capacities; indeterminate selection requires reopen.

The filesystem Home court exercises a killed Native publication before the
World occurrence, cold readmission of the original custody and unchanged head,
explicit release through Native's recovered-publication capability, and reopen
after release. This lower lane supports one initial product branch with an
InitialEmpty Signal recipe and uninstalled Bridge baseline. Recovered Released
rows require either an explicit no-Native-effect tag or the original complete
Native receipt, position and artifact digest. Readmission validates the complete
Native association inventory and rejects orphan or contradictory evidence.

Cold World occurrence readmission, recovered continuation, general authored
Signal/Bridge state and World checkpoint coverage remain unfinished. This crate
has no Query, Store or physical-runtime dependency. Query consumes it through
`worth_runtime_world::facade` (from `worth-query-execution` and
`worth-query-publication`) to publish application commits and report their
product outcomes.

## Attach a genuinely fresh Home

Store's concrete Home composition has two distinct owner entries. Existing
Homes use `readmit_world_home` with actual recovered Native authority.
`admit_fresh_world_home` instead requires the same Native runtime's
`FreshRelationalSourceAdmission`, validated before reading or constructing
World. The real protected World source must have no selected checkpoint and
all three journal heads must be empty. An empty source alone grants no right
to take this route; Store selects it from private physical new-Home custody.

The fresh entry shares the private execution/input/owner construction with
recovery and performs no recovered-effect discovery or recorded-component
reconciliation. Subsequent bootstrap selects the same live Native initial
root through the existing owner operation. Stops and source/receipt mismatches
retain their typed causes. This attachment contract does not establish
physical Directory close or original Native/provider graph retirement.
