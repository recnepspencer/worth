# Application resources

Applications declare a process-local request/response resource through
`worth-query-decl` and use it through `worth-query-host`. The installed provider
verifies its own issued attempt; Signal owns request, timeout, retry and
completion transitions. A transport acknowledgement or a copied completion
envelope cannot fulfill a resource.

Milestone 9.18.1 Phase 8 is accepted on 2026-10-27. Its
[ordinary application journeys](../../crates/worth-query-court-decl-host/tests/worth_query_court_decl_host/certification/application_graph/source_only/capability/resources/journeys/mod.rs)
and [owned-effect journey](../../crates/worth-query-certification/examples/observable_workflow/resource_monitor/journey.rs)
exercise the installed public API and its actual provider/cleanup owners.

The example's [source court](../../crates/worth-query-certification/examples/observable_workflow/resource_monitor/source_binding.rs)
forks a populated Product, drops an actual prepared program adoption, then
publishes on its sibling before starting the Resource. A closed State-admitted
instrument compares the retained Native source with both genuine reads; branch
versions and reserved occurrence counters cannot substitute for that source.

## Declare and install

Implement `ApplicationResourceBinding<Schema>` with an actual Access query
binding, readable scalar input/result/failure bindings and a portable provider
role. Access supplies principal and scope recipes; its ordinary query permission
and payload plan grant no resource permission. `scope` and `parameters` map the
input once at Start. Later actions reissue the funded original selector and
parameters without rerunning those mappers or retaining a cloned business input.

`ApplicationResourceDefinition::request_response` takes a fixed-delay retry
policy, a per-attempt timeout, independent Start/Inspect/Advance/Close
requirements, disclosure and limits. It preserves the archive encoding for the
original three timing fields.

Use `request_response_with_policies`, `with_policies`, or a family-specific
builder such as `with_retry` to configure an `AsyncResourcePolicies` bundle from
`decl::application_resource`. The bundle carries lifecycle, retry, timeout,
cancellation, stale-after, supersession, revalidation, observation, output
continuity, retention, diagnostics and replay. Durations use positive
nanoseconds on the installed resource clock. Extended bundles have a distinct
archive member tag and contribute their complete meaning to schema identity.
Installation compares the complete transported value profile with the typed
inventory before provider contact.

Configure the provider with the declaring contribution's
`setup.resource::<Binding, Provider, Clock, Source>(provider, clock_arc)`. All
resource pools in one runtime must share that exact clock Arc, clock/source
types, source identity and timeline. The complete resource batch is installed
last on the existing conditional graph and refuses a cell already containing raw
owned-async producers with unspecified tick units. Separate legacy runtimes keep
their existing units. Source coordinates are checked nanoseconds on the actual
resource cell, rather than a second managed-clock partition.

Provider heaps and external work remain the provider owner's responsibility.
The framework installs a Signal computation key for each bounded resource row.
A row keeps its key while it owns a result. A separate live-request budget
sizes the provider ingress backing, which is released after queue, provider and
Native cleanup. Provider-owned callback memory remains outside these budgets.

## Act through a fresh request

<!-- illustrative -->
```rust,ignore
// Illustrative: not compiled.
let resources = runtime.request(&actor, &scope).resources();
let mut resource = resources.start::<Assessment>(input)?;
let selector = resource.receipt();
resources.advance(&mut resource)?;
resources.close(&mut resource)?;
```

Start consumes typed input. A refused Start returns
`WorthQueryResourceStartStop::into_parts()` with the exact optional resource
handle and original cause. A row may already own accepted clock movement,
Native admission or a contacted provider. Retain that handle for a fresh Close;
the absence of a Native request does not erase an accepted clock outcome.

Every retained action freshly authenticates the actor and selects the original
branch's current Product and security. It resolves the complete original scope
identity, including generation, before protected row lookup, Busy, provider or
clock access. Birth principal is provenance, not a cached permission. A newly
authenticated actor needs the actual installed action and requested facets.

Availability, state, result, domain failure and cleanup detail have independent
disclosure slots. Governed methods consume a real admitted capability access and
refresh it on the same ResourceRead session as the requested action. Action
permission cannot expose a count or a payload. Plain Close requires Close alone;
it never inherits Inspect or result disclosure. `close_detailed` selects Close
plus CleanupDetail and retains those admitted booleans in the returned cleanup
evidence, including after a later control stop. Cleanup detail requires the
declared Count and Explanation influences. A detailed close can also return
`cancellation()` with the grace period reported by Signal for the cancelled
request.

`advance` uses the genuine Native timeout/retry policy. `revalidate` transfers the
same custodian through the actual World/source transition while preserving its
original business Product and input. `revalidate_with_outcome` also returns the
typed coalesced, denied, or replaced decision. Post-admission refusal leaves any actual
successor and pending wake cleanup in that same row. Before-due close uses the
existing exact retry-abort door; it does not advance time to manufacture cleanup.

With stale-after revalidation enabled, a successful result release arms a
Signal wake from the completion tick. Call `advance` on the same handle to
consume the wake when due. The refresh takes a live ingress slot only when
due and uses the original input. A retained result can stay visible while the
refresh is pending under `KeepLastGood`. Close retires the pending wake.

## Provider ingress and completion

The provider receives an opaque issued attempt and an ingress writer backed by
finite storage admitted at installation. Neither retains a borrowed execution
request. Writes validate the exact issued attempt under the same synchronization
that closes/reuses the lane. Old writers cannot complete a later attempt using the same ingress lane.
Cancellation of the opening request does not silently cancel later provider
ingress.

Progression seals one immutable frame and copies its admitted length into
contiguous scratch funded by the fresh original request. It releases ingress
locks before the arbitrary verifier callback. The verifier authenticates its
own actual issued attempt and returns a descriptive frame kind and scalar.
The framework measures/admit-retains that returned scalar, checks installed
limits and invokes the sole real admitted typed decoder. This is not a promise
to preallocate arbitrary provider-owned callback heaps.

An unverified buffered frame is distinct from an admitted Native queue item.
Each admitted enqueue receives exactly one dequeue; rejected/unverified backing
is released separately. Verified values remain owned through retained-result
capacity refusal without rerunning the provider. Result capacity is admitted
before Native stage/commit. Only genuine completion commit makes an ordinary
result available. A committed result may still retain timeout/provider cleanup
after a later original-request control refusal.

The public receipt is a selector, not a Native handle, permission, snapshot pin
or cleanup capability. Its clone retains the original funded scope/parameter
association. The runtime row owns Native/provider/queue obligations. Public handle
Drop marks only its exact allocated generation abandoned. A retained receipt can
be used by `reclaim_governed` after fresh Close plus Availability admission;
there is no resource browse/index or replacement authority minted from fields.

Closing a retained result addresses its own resource row and leaves other
resource keys and reused ingress lanes alone. Close refusal preserves the same handle. If cleanup completes but a later
request handoff stops, `denial.into_closed()` returns the actual completed cleanup
evidence separately from the original stop.

## Recovery and shutdown

`start_for_owned_effect` consumes an actual `WorthQueryRecoveryHandle` and its
genuine handle-bound inspect authority. Entry refusal returns any still-external
handle; an admitted row keeps it until authorized
`close_for_effect_recovery` returns that exact handle after resource cleanup.
Ordinary Close and abandoned-row handling cannot discard it.

The actual current terminal/outcome owner is checked before the original
committed outbox is read. That retained outbox proves original correlation and
commit provenance; it is not current effect status. The current check runs again
after arbitrary verification immediately before indeterminate admission.
Authenticated effects-indeterminate uses its genuine issuer and remains separate
from ordinary result commit. A timeout never implies external rollback and never
authorizes automatic redispatch. The recovery example's declared preimage
contract admits ownership/inspection; it does not certify or execute a corrector.

The existing `close_conditional_runtime(&mut self)` refuses while any installed
resource row is allocated, including Busy, abandoned and recovery rows. Freshly
close each exact occurrence first. Successful explicit runtime close clears the
installed resource registry, so old adapters cannot restart the pool.

This contract is process-local. Dropping all selectors leaves the bounded row
occupied; it does not authorize discovery or provider cleanup. Runtime Drop or
process termination cannot return a refused owner and makes no Native/provider
cleanup claim. A new runtime refuses an old selector's original branch through
the real typed selection boundary before provider, clock or row contact. It does
not reconstruct custody from a receipt, slot ordinal or display digest. Missing
original scope similarly retains the old obligation rather than assigning it to
a same-name successor.

## Declared resources across graceful Home reopen

Directory installation records the owned-async declaration meaning and issues
fresh Native ports after reopen. A resource records its original binding,
branch/commit, input and scope/parameter provenance before provider contact.
Graceful Home close freezes accepted ingress before discarding its backing,
then invokes the same original provider, queue and Native cleanup owners.
A Pending provider or refused Native release refuses Home close and retains the
original owner. An owned-effect resource still requires its explicit
`close_for_effect_recovery` handoff; Home cannot discard that recovery handle.

Retain `handle.obligation_identity()` (also on its receipt) for that exact
original work. It is descriptive DATA and grants no action or disclosure.
After close/reopen, `application_resources(...).retained_state::<Binding>(&input, identity)`
returns the original obligation and recorded terminal posture under fresh
State admission. `with_retained_result` uses the Result facet and admitted typed
decoder. When metadata is governed, supply the fresh admitted capability to
`retained_state_governed` or `with_retained_result_governed`; action permission
alone does not disclose metadata. Accepted but unverified ingress is retained as bytes and cannot become
a result. `discharge_retained` uses Close admission to discharge only logical
custody with a recorded actual release. It neither starts a replacement provider
nor manufactures a Native released capability from the record. A quiescent kill
without recorded release leaves typed pending custody; cold physical discharge
is the C3 owner contract.

## External work across graceful Home reopen

A supported Directory Home records an external dispatch attempt before contact
and preserves its recorded outcome, original correlation and idempotency
association across graceful close/reopen. Unknown external effects remain
unresolved until the external owner's admitted procedure establishes their fate.
Payload rejection is recorded as proven no effect.

Install fresh transport and inbound verifier owners after opening. Authenticated
callback custody, duplicate detection and terminal acknowledgement are durable.
Recovery handles require fresh original-input admission after reopen, retain the
original claim and deadline, and use the actual original World/Native sources.
See [application aftermath and recovery](../execution/application-aftermath-and-recovery.md).

The Bank rail integration covers a separate actual rail process and its
independent consequence ledger. It does not make the external party durable.
Crash interruption of dispatch or callback publication remains uncertified.
