# worth-query-host

`worth-query-host` is the entry-band audience facade for applications and host
runtimes that install and execute Query behavior.

Use:

<!-- illustrative -->
```rust,ignore
// Illustrative: not compiled.
use worth_query_host::facade::{admission, domain, primary_graph, publication, runtime};
```

The host facade exposes the production Query authority graph without exposing
Query implementation modules, certification-only replay, or raw lower-runtime
internals.

**Writing an application?** Start with
[Build an Application](../../../../docs/build-an-application.md). It shows the real calls, in order: install
or reopen a Home (`WorthQueryApplicationHomeRequest::open_in_advancement`), run
program-owned actions (`retain_operation`, then fresh-request `advance`), install a workflow vocabulary
and publish, start, and advance workflows, and adopt a new program on a
branch. For the Home lifecycle in one page (open, write, retry, close, crash
behavior, discard, checkpoints), read
[Use an Application Home](../../../../docs/application-home.md). This README
covers the host's deeper contracts.

## Cargo features

Both Query facades default to `full`, which includes every optional entry point.
Disable default features on both dependencies to build only the capabilities you
select. This example uses the code-graph profile from issue #735. Adjust the
paths to your checkout.

```toml
[dependencies]
worth-query-decl = { path = "worth/workspaces/worth-query/crates/worth-query-decl", default-features = false }
worth-query-host = { path = "worth/workspaces/worth-query/crates/worth-query-host", default-features = false, features = ["directory-home", "signal", "semantic-git", "multikey-indexes", "rebac", "blobs"] }
```

The Host core provides Directory and Memory Homes, Signal and Bridge, Semantic
Git, multi-key indexes, ReBAC, and blobs. The six names in the example select
services already included in the Host core. An empty Host feature list builds
the same core. Cargo unifies features across callers, so another dependency on
either facade with defaults enabled can add its optional capabilities back.

| Optional feature | Facade | What it compiles |
| --- | --- | --- |
| `archives` | Host | The `packages` codec crate and offline review/branch-delta archive import and export. Ordinary branch merges and review packets are core. |
| `external-effects` | Host | `Home::inbound()` and transport configuration for the ordinary Home. Shared publication and effect recovery remain in Query execution. |
| `gestures-undo` | Host | Workspace gesture authoring, gesture-driven feature refresh, and personal undo and redo controls. Existing history readmission and snapshot-at-head reads remain available. |
| `persistent-naming` | Both | The naming role and discriminator derives. On Host, it also enables the specialized `session.naming()` read. The naming vocabulary, merge contracts, and runtime lineage owners remain available. |
| `remote-sessions` | Host | Shared scope-grant authoring, the authenticated client and server, and their transport codecs. |
| `schedules` | Host | Civil calendars, the recurring rule derive, temporal producers, and Session clock and catch-up APIs. |
| `workflows` | Host | Typed Home workflow attachment and ordinary Session workflow operations. Declaration and execution contracts shared with installation and history remain available. |

Spatial indexes, Signal resource/temporal/presentation support, and Store tiering
and retention are still part of shared dependencies. Query execution domain
extraction ([#773](https://github.com/recnepspencer/worth/issues/773)) is a
prerequisite for trimming more of the workflow, aftermath, and naming runtime.

## Open, initialize and reopen a Home

Construct `WorthQueryApplicationHomeRequest` with a `MemoryOnly` or
`Directory(path)` location, the validated program, support roster, schema,
contribution configuration, build identity, limits and `initial_state` callback.
Call `open_in_advancement(&phase)` inside
`application_contribution::with_bootstrap_advancement_from_request` using the
original setup request. The outer result describes bootstrap entry; the inner
result is the Home or `WorthQueryApplicationHomeOpenRefused`. Keep both failure
boundaries distinct. [Build §4](../../../../docs/build-an-application.md#4-install-or-reopen)
shows the caller sequence.

Keep the returned `WorthQueryApplicationHome` and borrow `home.runtime()` for
requests. The Home owns its filesystem lease and lifecycle. Store decides
whether a Directory is genuinely new: only that disposition invokes
`initial_state`. A successful fresh open durably publishes completed seed/index
installation before its first World root becomes available. An existing or
partially initialized directory never becomes a fresh initialization opportunity.
Do not rerun seed suppliers after an owning opening refusal.

Fresh Memory and Directory bootstrap publish the same completion commit after
all seed batches and indexes succeed, before World genesis. Its record binds
installed package/schema meaning, the terminal seed receipt and aggregate
counts; it gives Memory no durable association. Completion refusal retains
accepted seeds; Directory keeps the same Home through its owning opening
refusal, without replaying initialization. Retired development completion
formats refuse Query readmission with a typed recovery denial; no migration runs.
Reopen the same Directory with the same admitted schema/program meaning and
ordinary Home request. Existing artifacts readmit their completion and program
activation at the recovered World root; the initializer and seed suppliers
never run again. Reads use that published World basis even when an independent
Native commit is newer. Recovered index definitions and their selected-basis
generations must be admitted before service escapes.

### Directory installation and graceful continuation

Directory installation admits declared Relational, Signal and Bridge components,
producers, managed resources, conditionals, temporal definitions and workflows.
There is no family-phase support gate. Opening readmits recorded owners against
current installed meaning; it does not replay initializers or business handlers.
Original descriptions, assessments and output demands are descriptive DATA; fresh
authentication and actual Home readmission supply authority after reopen.

External dispatch, inbound completion and aftermath custody survive graceful
close/reopen without duplicate contact. A failed live resource release refuses
close and preserves its owner. After an unclean end, reopen retains a Native
effect without its World occurrence as recovered `ProductUnpublished` custody
that the same key continues without rerunning its handler, durably releases a
no-effect original before service, reopens an unresolved branch creation as
recovered custody, and resumes a program transition reopened with the same
request (a changed plan refuses `TransitionPlanDrift`), and admits every
unobserved external dispatch attempt from the ended incarnation by durably
recording `Unresolved(UnknownProviderOutcome)` before service so recovery
handles and authentic callbacks resolve it under the rail's contract. The
temporary D18 `UncleanRecoveryUnsupported` refusal surface and
`unclean_recovery_unsupported()` accessor have been retired (C5); damage-shaped
Signal or fork mismatches refuse directly as
`WorldReadmissionDenial::OrphanSignalAssociation` and
`WorldReadmissionDenial::MissingCreationIntent`. Contended and discard-pending
opens are matched by `physical_refusal()` and `ApplicationHomePhysicalRefusalKind`.
Managed runs, managed cleanup and application-resource requests outstanding at
process loss are cold-released before service (original kept, `cold_release`
reported, never a completion), so graceful close succeeds and the ordinary
discharge doors remove them. Track C1–C3 crash-recovery cases, C2
cost/bounds/World history durability, and C5 retirement are complete on
Directory Home; Track C4 / Landing 3 runs the exhaustive adversarial crash
oracle and Tier-3 certification.

Correction contracts still refuse unsupported relation pre-images, compensation,
output material and coupled outputs with their named shape denials. Genuine
no-output divergent corrections and reapplication use exact ancestry and target
custody. A fresh empty cache is never proof that an output-bearing contract has
no generations. MemoryOnly remains available without a restart guarantee.

`WorthQueryApplicationHomeRequest::with_authorization_time_source(source)`
installs an Execution time sampler for capability admission and revalidation in
either location, including reopen. Pass `Arc<ControlledTime>` for deterministic
time or use `WorthQueryRuntimeClock::new(sampler)` to supply an existing sampler.
A fresh Home samples once to stamp its seed. Directory reopen installs the
sampler for future decisions. An authorization decision that needs an
unavailable sample returns `TrustedTimeUnavailable`.

### Writer contention and incarnation

Two processes opening the same Directory through the Host cannot both become
writers. The process holding the real Store Application mutation lease serves;
a competing opener receives the typed physical `MutationOwnerContended`
refusal. After the writer dies without closing, a new process can acquire that
lease and reopen the journal-only Home. Process death releases the lease; it
does not attest to completed application cleanup.

Each open has a new Home incarnation. A prior-open branch selector refuses with
`WorthQueryProductBranchAdmissionRefusalKind::StaleIncarnation`, retained
capability access with `WorthQueryApplicationInspectionStopKind::StaleIncarnation`,
and a retained provider-session grant with
`WorthQueryProviderSessionDenialKind::StaleIncarnation`. The receiving Home
checks the fence before disclosure or provider effects, including before an old
selector could resolve an otherwise valid idempotency key. Reacquire selectors,
capabilities and sessions from the new runtime under fresh authority.

Retained capabilities and `WorthQueryProviderSessionGrant` carry their issued
identity and grant without retaining the old Home's live ports. Advanced
integrations call `runtime.prepare_provider_session_grant(&phase, grant, receiver)`
with a lazy constructor for `WorthQueryProviderSessionReceiver`; the current
receiver supplies live resources only after the incarnation check. Physically
prepared sessions retain their original request and Drop-abort custody. Recorded
occurrences and receipts are data that the new owner may admit; they are not old
live capabilities.

### Rebuild with a new implementation identity

Issue a fresh `ApplicationBuildIdentity` UUID for every complete build. Opening
the same supported program/schema with that new identity is admitted, preserves
authored binding and durable history, and does not rerun the initializer or
eagerly regenerate outputs. Same-build demand verifies recorded accepted output;
a changed build regenerates stale output on demand under its original owner.
Freshly authenticate and readmit that owner through the reopened Home.

## Commitment and same-key retry

An ordinary Directory mutation uses its stable original key, intent and selected
product affinity. `WorthQueryApplicationMutationOutcome::Committed` returns the
new live receipt and Rust result. A same-key retry can return `RecoveredCommitted`
with `WorthQueryRecoveredApplicationCommitReceipt`, read from original owner
artifacts without replaying the business handler. Changed intent refuses with
`IdempotencyIntentDrift`; stale or foreign product selection refuses before an
effect. Preserve the original key across response loss and process restart.

Inspect `outcome.recovered_receipt()` for original Native semantics, old/new
product references, publication attempt, intent, outcome identity and exact output
settlement. This is recorded evidence, with no live output capability,
`Performed` delivery, snapshot or reconstructed Rust handler result. Query current
state separately. MemoryOnly receipt coordinates do not establish durable backing.
For an authorized historical read, `request.at_original_receipt(&phase, &receipt,
maximum_history_work)` asks the current owner to select that original occurrence;
it may refuse unavailable history. `at_recorded_commit` takes a Home-scoped
`DurableCompositeCommitIdentity` and also requires fresh owner admission.

A timeout, cancellation or transport loss alone does not decide whether an effect
committed. Keep returned `ProductPreparationPending`, `ProductUnpublished` or
indeterminate custody. Same-key observations cannot replace its original owner.
`try_into_recovery()` on pending preparation returns that original recovery
custody, or the same pending terminal when busy. For a live persistent owner,
`RuntimeWorldRecoveryDenial::ReopenRequired` and
`ProductUnpublishedNextAction::ReopenRequired` direct the caller to preserve its
stable data, end current Home ownership and reopen the same location. Old
recovery handles cannot cross incarnations. Zero observed effects are not proof
of no effect, and lower recovery does not recreate a Rust business result.

Existing service readmits World recovery, outbox, inbound-completion,
correction, and aftermath custody across graceful close and Track C1–C3 process
kills. Damage-shaped owner mismatches refuse before service as typed
`WorldReadmissionDenial` errors (D18 `UncleanRecoveryUnsupported` has been
retired); keep that owning opening refusal and follow its close
route. `ProductPreparationRefused` is a
terminal preparation failure, with no publication/retry door; its carrier may
still own partial reservations until ordinary unbudgeted destruction.

## Close a Directory Home

Release ordinary request/read owners and runtime aliases, then consume the Home
with `home.close(&original_request)`. A held alias, active owner, supplier refusal
or interrupted cleanup returns `WorthQueryApplicationHomeCloseRefused` with the
same actual custody. Inspect `query_denial()`, `directory_denial()` and `detail()`;
retry that owner with `try_close(&fresh_request)` after addressing its cause.

`resume()` returns the same serving Home only if refusal occurred before seal.
After seal, the retained close task continues retirement; sealed ordinary ports
do not resume service. Ordinary handler retirement consumes its installed
registry entry, slot, handler Arc and invocation capability. An active-handler or
erased-slot alias can refuse `Busy`; supplier-internal shared state retains its
supplier contract. A successful `WorthQueryApplicationHomeClosed` reports
`is_closed()` and `outcome()`. Its inert retired payloads remain owned until
explicit unbudgeted `reclaim()` or abandonment. Dropping a Home is not successful
close. The Directory close method does not provide a completed MemoryOnly close;
its owning refusal can return the original MemoryOnly Home through `resume()`.

An installed authentication-event signing registry retires intact with its
original Query owner. Close retains its inert supplier custody until explicit
`reclaim()` or abandonment. A separately retained external authentication owner
remains usable; closing the Home does not revoke that service. A retained
program-runtime alias still refuses close with `Busy(ProgramRuntime)`.

Dispatch and inbound-completion custody survive graceful close. Reopen retains
accepted messages, their original audience, pending completion and acknowledged
deduplication meaning. Supply fresh verifier and transport configuration, then
use inbound maintenance to continue retained work. Recorded completed transport
observations continue without contacting the rail again. Expiring an
acknowledged message preserves the canonical completion. Unobserved dispatch
attempts across a process kill are recorded as `Unresolved(UnknownProviderOutcome)`
before service (C3.5); full adversarial-oracle and Tier-3 certification runs in
Track C4 / Landing 3, and remote exactly-once remains governed by the external contract.

Dispose of a development directory with
`discard_home(WorthQueryApplicationHomeLocation::Directory(path))` only when its
lease is free. Discard destroys its data; it is separate from close. A held lease
refuses `MutationOwnerContended`. Interrupted discard leaves `discard.pending`,
and opening refuses `DiscardPending` until another explicit discard completes.
Match a contended or discard-pending open through
`WorthQueryApplicationHomeOpenRefused::physical_refusal()` and its `kind()`
(`ApplicationHomePhysicalRefusalKind`).
The next successful open after discard initializes a new Home identity.

### Checkpoints

A Directory Home runs checkpoint maintenance after advancements when a journal
reaches its `with_checkpoint_limits` threshold. `home.checkpoint(&request)`,
`inspect_checkpoint(&request)` and `recover_checkpoint(&request)` act on the
Directory's actual checkpoint owner; MemoryOnly returns
`WorthQueryApplicationHomeCheckpointDenial::MemoryLifecycleRequired`. See
[Checkpoints](../../../../docs/application-home.md#checkpoints).

### Development workflow with program transitions

Attach workflow choices to the transition request with
`.with_workflow_dispositions(choices)`. The same fresh inventory and legality
checks used by live adoption govern those choices. The total policy
`WorthQueryWorkflowDispositions::retire_and_cancel_unperformed()` retires current
definitions and cancels only unperformed instances; performed effects,
outstanding approvals and owner custody still refuse. Ending provenance records
the actual durable Home World owner from the checked request, never a principal
invented for the Home. These framework writes enter the canonical target step
after the authored-body fence and before intent recording.

Workflow records survive graceful Directory close and reopen. Home transitions
apply the ordinary workflow disposition rules; retirement and cancellation are
retained across successor-only reopen. Opening supplies no executable target
workflow vocabulary, so carriage cannot establish target coverage there.


When a Directory Home's recorded program or schema differs, supply the actual
successor declaration and program on the open request. Call
`successor.with_program_transition(predecessor, resources, author)` before
`open_in_advancement`. The predecessor is a request carrying the old declaration,
program and configuration; its location and initializer are not executed. The
successor request supplies the physical location and opening options. Each
schema type must describe its own complete static declaration; supplying an
edited declaration under the old type refuses with `SchemaMeaningChanged`.

The author borrows a read-only predecessor source and a prepared target. Use
`source.entities` or `source.relations` with a scan limit, and obtain field
locators from `source.planned_field` or `target.planned_field`. Return a complete
`WorthQueryHomeProgramTransitionPlan`: a nonempty `steps` vector, one `target`
position and, when the Native schema changes, its `schema_transition`. The
`home_program_transition` facade exposes the existing relational intent and
schema-proposal DATA; it exposes no Native runtime or publication grant. All
three `DerivedIndexMaintenanceBudget` limits must be finite and positive.

Opening readmits the old owners before invoking the author. It records the
complete intent, performs each positioned step once, and acknowledges the new
binding before returning the successor Home. User bodies can change authored
Relational records; private Query records and materialization mutations refuse
before the intent. The framework updates the existing activation record.
Signal/Bridge mutations remain unsupported in this lane.

The author lens is admitted by the actual Home owner. Native verifies its
attached Home seal, incarnation and exact source admission before exposing the
predecessor view. Descriptive owner coordinates cannot substitute for that
request, and planning permission does not authorize a transition step.

Fresh and already-current Homes skip the transition author. After a successful
transition, close normally and reopen with the successor request alone. Existing
entities and durable history remain in the same Home; neither initializer is
replayed. A refusal owns its actual preparation and Home phase. Inspect
`refused.phase()` for the typed outcome and retain the owner after an intent has
been recorded.

#### Interrupted transitions

Reopening an interrupted or process-killed relational transition with the same
successor transition request resumes it (a changed plan refuses
`TransitionPlanDrift`, and a different successor refuses `TransitionPending`).
Authored Signal programme migration remains deferred to its later migration
phase.

### Durable branch creation, retirement, and history disposal

On a Directory Home, durable branch creation (including Native and Signal forks),
durable branch retirement, and durable history disposal publish through World's
authoritative journals. Created branches, forks, and retired-branch states
survive graceful close/reopen and quiescent kill/reopen, while disposed history
is released once and is not resurrected on reopen.

## Explain a query result or source operation

Start with `request.inspect::<ReadBinding>(&original)` for a completed query or
`request.inspect_source::<SourceDisclosure>(&source_receipt)` for an authored
operation. Choose reference inspection, comparison, a producer connection, or
materialized original values through `facade::causal_inspection`.

[Inspect original evidence](../../docs/capabilities/cross-runtime-causal-inspection.md)
shows how to keep the right receipts, query a producer settlement and admit the
current metadata/diagnostic access each request needs. Use it for audit and
debugging views that must describe the original work after later state changes.

## Audit reads: past commits, change logs, provenance and impact

A session answers an audit view's questions in one call each, under its own
principal and policy: `snapshot_at_commit`, `snapshot_at_recorded_commit` and
`snapshot_at_original_receipt` pin an earlier commit; `record_history::<History>`
reads a record's governed change log; a snapshot's `workflow_audit` reads a
workflow instance's transition audit trail and `causal_timeline` reads both at
one commit; `source_provenance::<Disclosure>` materializes what an authored
operation wrote; `entity_impact` and `referenced_by` report what depends on an
entity type and which records reference one record. Every read admits the
principal afresh and refuses rather than returning less. Types are in
`facade::audit`; see
[Causal audit reads](../../docs/capabilities/causal-audit-reads.md).

## Contribution-Composed Applications

Pure domain value crates own their values and validation without importing Query.
Entry-local bindings associate those values with stable portable identities,
codecs, and declared units or frames; established wire identities stay stable.

Entry packages implement `ApplicationSchemaContribution<Schema>` to declare
members and `WorthQueryApplicationContribution<Schema>` to declare required
producer and conditional contracts and configure their handlers, invariant
factories, providers, and conditionals. Each entry owns its `Configuration` type.
The root lists its contributions once; the macro carries that same list into
`ApplicationSchemaComposition::Contributions` and the host configuration tuple.

The [public consumer fixture](../worth-query-certification/fixtures/consumer_entry/consumer_root/src/main.rs)
checks separately compiled contributions and static program validation. The
[ordinary product workflow](../worth-query-certification/examples/ordinary_product_workflow.rs)
installs a validated program in a Directory Home with
`WorthQueryApplicationHomeRequest`, advances a declared source-only owning action, reads the
successor, and closes conditional resources. Its source is the executable host
entry example.

The [authored workflow](../worth-query-certification/examples/authored_workflow/main.rs)
authors a definition around one reusable review component, publishes and discovers
it, rejects a proposal so the retry asks for a revision, approves and applies the
revised effect, then publishes a second revision; a start from the superseded
revision is refused naming the current one.

For an ordinary installed feature, start with the Host facade's
[complete feature definition](../../../../docs/build-an-application.md#complete-feature-definitions):
`worth_query_application_program! { pub feature Definition<S: Bound> for Feature => Runtime { ... } }`.
Its typed `action` and `required_pair` members project schema access, feature
specs, output roots, contracts and runtime slots through the existing owners.
Supply actual handler/provider/readiness values to the generated runtime;
`WorthQueryFeatureDefinition::contracts` and `configure` install that same
definition. The runnable
[required-feature example](../worth-query-certification/fixtures/consumer_entry/topology_entry/examples/required_feature.rs)
uses both an ordinary action and a required production pair.

The lower-level `WorthQueryApplicationContributionContracts` and
`WorthQueryApplicationContributionSetup` remain available for specialized
composition and resolve installed bindings internally. A required Initial and
Preserve member uses one
`WorthQueryRequiredFeaturePair<Schema, Feature, Initial, InitialReadiness,
Preserve, PreserveReadiness>` alias. The complete definition projects that alias
through the existing feature-spec, contract and setup owners. When using those
owners directly, use the same alias in `.required_pair::<Roles>()`,
`contracts.feature::<Roles>()?` and `setup.feature::<Roles>(runtime)?`.
Construct the two role values with
`WorthQueryFeatureRoleRuntime::new(handler, provider, readiness_configuration)`
and combine them with `WorthQueryFeatureRuntime::new(initial, preserve)`.
The producers' associated types supply operation, provider, family and output
role; the carrier derives each readiness owner's producer association. Keep its
predicate and native output-readiness binding at the existing readiness owner.
Do not maintain separate paired producer/conditional registration lists or copy
that association into `REQUIRED_PRODUCERS`.

The [required-role guide](../../../../docs/build-an-application.md#required-initial-and-preserve-output-roles)
and runnable [required-feature example](../worth-query-certification/fixtures/consumer_entry/topology_entry/examples/required_feature.rs)
show the whole program, configuration and installation path. A standalone
conditional without a required production pair still uses
`contracts.conditional` and `setup.conditional`; independent handlers and
invariants keep their existing setup methods. For operation access, use one
typed `worth_query_operation!(... access { ... })` declaration and install it
with `schema.declared_operation::<Operation>(definition)`; see
[operation access](../../../../docs/build-an-application.md#21-declare-operation-access-once).
The sealed tuple traversal checks the complete installed contribution inventory
before invoking configuration. Missing handlers fail before `initial_state`;
producer applicability and required invariant closure, conditional dependencies,
and invariant factories are validated and installed before it runs. The initializer
borrows the unpublished typed graph and its installed schema, seeds initial
state, and returns a typed graph installation result. Successful program
construction returns `WorthQueryProgramApplicationRuntime<Schema, Program>`.

`WorthQueryApplicationLimits::new` accepts World resources, an application
query profile and a conditional evaluation budget. Installed handlers implement
`decide` and `build_candidate`; computing handlers override `prepare_decision`
and return the installed computation's `decision_plan`. Decision reads retain
facts, and `CandidateWriter` stages the actual changes for invariant validation
and atomic publication. Handlers supply no candidate-size or validator-work quote.
A request does not retain admission or a selected World between executions.

## Owning fixed and source-only actions

Install a program and declare the exact typed action occurrence and its delivery.
`request.mutate(intent)` returns `WorthQueryOperationBuilder`; it exposes original
source preparation, preconditions and fallible `idempotency_owned(key)`, followed by
`retain_operation::<Program, Action>(&runtime)`. Fixed and source-only callers
cannot execute, prepare or recover through that builder or its borrowed-key view.
The selected action carries composition instance, feature, binding and delivery;
a binding label alone cannot select its contract.

Declare each ordinary action with `.action::<Binding, Delivery>()`, its applicable
metadata clauses, and `.finish_action()`. Metadata cannot be overwritten and
must not be split into another action to attach delivery. The sealed
`ApplicationActionReference` selects the exact occurrence; Installation resolves
the full actual action, including metadata, for later comparison.

Fixed, discovered and SourceOnly owners retain the authentic installed runtime
allocation. Fixed/discovered returned owners have no construction-runtime
lifetime and can be stored after the constructing borrow ends or handle is
dropped. Keep a separate genuine runtime handle to create fresh requests;
operations expose no runtime accessor or `Deref` as an admission entrance.
Native source/output/cleanup obligations remain move-only.

Bind workflow vocabulary and other unique-runtime configuration before cloning
handles or retaining operations. Every `retain_workflow_spec` refusal preserves
the original runtime, installed spec and signing owner in
`WorthQueryWorkflowRuntimeBindingRefusal`; inspect `denial()` and consume
`into_parts()` to recover them plus the denial. `support_workflow_spec` returns
`Err((original_spec, denial))` while its borrowed runtime remains owned by the
caller. Runtime close refuses `RuntimeKeepaliveRetained` while another genuine
handle or operation retains the allocation. Release those keepalives before
retrying configuration or runtime close; successful operation close releases its
own keepalive, while refused close retains the whole owner.

Capture the original meaning once. Supply a fresh authenticated ordinary request
for every `advance`, delivery and close. Native admission checks current authority
and the original runtime/branch/program affinity. The descriptor is not a grant.
Recovery promotes the original native carrier; registered replay rejoins its
original outputs without running the source handler. Recovered evidence does not
manufacture the original handler result.

A fixed settled owner borrows its complete settlement for `read_current` or a
finite `read_current_with_policy`; the currentness check and declared query share
one observation and one native phase. Read refusal retains the owner. Stale
settlement supports `read_historical` and `close`, never output advancement.
No-projection delivery uses `deliver_current` without a dummy query. Source-only
completion is distinct from required-output settlement; retained delivery selects
the action's authentic original commit observation.

Completion and delivery retain independent cleanup. `close` returns the complete
owner with a typed denial when cleanup refuses. Drop is abandonment, not external
cleanup or crash durability. Only existing native checkpoint/recovery contracts
survive process loss.

The [compiled original descriptor capture](../../../../docs/build-an-application.md#capture-complete-original-meaning) is exercised by the real
public result-set court.

The real result-set court calls the compiled capture with nondefault preconditions before
an actual post-effect append failure. It reads the resulting source and outputs
independently after native recovery. No original intent clone is required per pump.

### Owning discovered delivery and deliberate native control

Ordinary discovered actions use the same `retain_operation::<Program, Action>`
entry with a declared discovered delivery. Keep the returned move-only operation
on progress and refusal and supply fresh authority on each `advance`. Native
partial recovery, committed-retention retry, registration and fanout stay inside
that owner. A settled owner checks all original discovery facts and every output
settlement at the same retained observation and phase as the declared scalar or
batch read. Explicit no-projection delivery has no query selector.

Current delivery refusal preserves the settlement, original descriptor and
cleanup. Historical reads use its original declared selector and retained basis
with fresh authorization; they never claim Current. Fresh handler results remain
distinct from recovered native evidence, and registered replay never reconstructs
a result. Terminal custody has no advance entrance and cannot abandon unresolved
native obligations through a successful close.

For independent native custody tests, select `request.advanced().mutate(intent)`
before `execute_performed_discovered`, unpublished recovery or promotion.
Registered native recovery also starts at `request.advanced()`. These controls
preserve actual partial/source owners and return them on refusal; they are not
ordinary business retry helpers. See [owning discovered actions](../../docs/foundations/ordinary-application-front-door.md#owning-discovered-actions).

### Advanced fixed publication and recovery

Use the [ordinary owning entry](#owning-fixed-and-source-only-actions) for fixed actions.
The current native builder lives under `application_entry::advanced` and is reached
with `request.advanced().mutate(intent)`. Manual output start and registered fixed
recovery require `request.advanced()` as well.

Fixed required roots use `execute_performed`, which now owns its original
preparation independently of the starting request and runtime borrow. Start and
advance it with an explicit program runtime and fresh request. A genuine
`ProductUnpublished` fixed source retains its typed demand and native partial;
`recover_unpublished_required_in_advancement` and
`promote_recovered_required_outputs_in_advancement` use a caller-funded phase
for the checked native transition and original-carrier handoff. The promoted starter is result-free: it does not recreate the
original handler result. All independent read, publication and cleanup results
remain owned by the returned recovery result. A committed retention refusal
keeps its original result, preparation and carrier for a fresh exact-key
`retry_required_output_retention_in_advancement`; it is not an unpublished outcome.
The `RequiredOutputDenied` variant carries an opaque
`WorthQueryRequiredOutputRetentionFailure`. Its borrowed receipt, result and
denial accessors leave the original demand and native custody paired; pass the
whole failure to the retry entrance, which returns complete custody on refusal.

Both output-source lanes retain unsupported `Indeterminate` outcomes with
their original preparation in non-actionable `Blocked` custody. They are not no-effect outcomes or evidence that recovery
finished. Workflow recovery remains outside these entrances.

> **Ordinary owning actions.** Fixed, discovered, source-only and guarded workflow actions use
> `retain_operation` and fresh-request advancement, delivery and close. Deliberate
> native custody controls require `advanced()`. Guarded workflow actions retain
> their original issued requirement in an ordinary owning operation.

A native candidate-preparation refusal before product publication is a typed
`Denied` outcome, with its original native error available through
`native_preparation_error()` on the application denial. That error retains its
context and commit log; diagnostic `Debug` does not dump the log. Native
cancellation and deadline refusal remain `Cancelled` and `TimedOut`. Deferred,
durability-unresolved and uncertain publication outcomes retain their existing
recovery obligations; preparation classification does not turn them into denials.

Ordinary graph demands use `WorthQueryOutputDemandControls::default()` and inherit
the installed host policy. Configure that policy once with
`WorthQueryApplicationLimits::with_output_demand_resources(...)` and
`WorthQueryOutputDemandResourceProfile`; currentness work, producer work, producer
retained bytes, and settlement attempts are separate dimensions. Explicit caller
controls and child artifact limits only narrow the relevant dimensions. A handle's
`settle(&request)` owns bounded progression and reports `Pending` when necessary;
applications do not implement retry counts in query-work units.

Before delivering stored output values, select one fresh retained observation.
Its `require_current_output_demand` checks a direct root/dependent settlement;
`require_current_program_output` checks the whole program settlement. Both require
native source lineage at that same observation, including receipt-free checkpoint
reuse. Read the descriptive fields through that retained request after admission.

Directory Home durability retains the selected native output's producer/source
locator even when its cached Ready demand has been reclaimed. A locator without
accepted source facts is prior-output custody only: after reopen the installed
Preserve producer must read and revalidate its inputs before current delivery.
Persisting a stored output does not establish that it is current. Family
publication order selects the active output, so an older Initial row cannot
displace its Preserve successor or a distinct output family. Accepted payloads
are retained only for that selected native family head, across both newly
accepted and recovered records. After reopening a Directory Home, an ordinary
`current_output` read can verify the retained head before any output demand;
changed tracked source facts or native output evidence deny the stale
publication rather than reviving an older Initial row.

Derived checkpoints and recovery on Directory Homes are driven through
`home.checkpoint(&request)`, `home.inspect_checkpoint(&request)`, and
`home.recover_checkpoint(&request)` under the caller's admitted
`ExecutionRequest`. Relational program transitions use
`WorthQueryApplicationHomeRequest::with_program_transition(...)` (including
reopening an interrupted or process-killed relational transition with the same
successor request); authored Signal programme migration remains deferred to its
later migration phase. The interim D13 byte-blob checkpoint
capture/restore/repair surface has been retired.

A family read rejects an older candidate when its own recorded facts or native
output witness prove it changed, even if its upstream is pending. Unchanged own
evidence still returns `PendingUpstream`; it never establishes upstream currentness.
This lets a value-changing Preserve settlement remain selectable without an older,
conclusively stale Initial candidate hiding it.

A required refresh executes under the mode issued by its accepted predecessor.
After its exact Current join, an existing caller can follow that completed
refresh across selected-program and program-output modes. The caller retains
its own advance authority; unfinished execution still requires the successor
mode and installed producer edition to match.

Ordinary mutation bindings carry scope, source and output meaning; they do not
ask authors for candidate-size estimates. `CandidateWriter` checks each actual
change against the declared operation, and publication validates the candidate
and affected untouched neighbors. Native request controls, allocation failure,
currentness and invariant checks still apply.

`application.discovery()` exposes declaration-derived `mutations()`, `queries()`,
`query_requests()`, and `fields()`. These describe portable input/result and typed
denial identities, scope/effects, units/frames, and installed request-binding
availability. Availability describes installation; every execution still performs
fresh authorization and currentness checks.

Committed mutation receipts expose `outputs_of::<Contract>()` and
`committed_changes()`.

An output role is a marker type, and its `WorthQueryApplicationOutputRole` impl
is the declaration. The impl names the schema, the output contract, the entity
marker, the action (`WorthQueryPreserveOutput`, `WorthQueryCreateOutput` or
`WorthQueryRetireOutput`), the cardinality (`WorthQueryExactlyOneOutput` or
`WorthQueryAtMostOneOutput`) and the role name. The sealed
`WorthQueryApplicationDeclaredOutputRole` derives the role's `DESCRIPTOR`, which
the contract lists in `ROLES`. A role belongs to its contract, so one marker
serves every binding whose `Output` is that contract:

<!-- illustrative -->
```rust,ignore
// Illustrative: not compiled.
pub struct CreatedAccountOutput;

impl WorthQueryApplicationOutputRole for CreatedAccountOutput {
    type Schema = BankSchema;
    type Contract = CreateAccountOutputs;
    type Entity = Account;
    type Action = WorthQueryCreateOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "account";
}

impl ApplicationMutationOutputContract<BankSchema> for CreateAccountOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<CreatedAccountOutput as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}

candidate.create_output::<CreatedAccountOutput>(&created)?;
let account = receipt
    .outputs_of::<CreateAccountOutputs>()?
    .entity::<CreatedAccountOutput>()?;
```

A generic schema declares a generic marker,
`struct AnchorOutput<Schema>(PhantomData<fn() -> Schema>)`, with one impl that
covers every schema.

Every use names the marker, and a use that disagrees with the contract fails to
compile. `create_output`, `preserve_output` and `retire_output` bound the role's
contract to the handler's binding and its action to the writer.
`DecisionReader::prior_output::<PriorBinding, Role>` bounds the contract to
`PriorBinding`. A producer's `type OutputRole` must be an exactly-one role of its
operation's contract, for the entity its output family names. Each use also
evaluates the derived `DECLARED` constant, which fails unless the contract's
`ROLES` lists the role with the same name, entity, posture and cardinality.
`DECLARED` is evaluated when the use is compiled to code, so that error appears
in `cargo build` and `cargo test` but not in `cargo check`, and not in a generic
function nothing instantiates.

A commit receipt and an output-demand settlement store their outputs erased, so
they can be cloned, archived, recovered and readmitted without a type
parameter. `outputs_of::<Contract>()` is the one typed read: it checks once, at
run time, that the commit was made under `Contract`, and refuses any other
contract with `ForeignContract`. It returns
`WorthQueryApplicationTypedOutputCorrespondence<'_, Contract>`, whose `entity`,
`member` and `family_entries` bound each marker's contract to `Contract`, so a
read of another contract's role or family fails `cargo check`.

The cardinality decides the shape of every read. An exactly-one role must be
bound: a completed candidate that leaves it unbound is refused with
`MissingOutputRole`, and its reads return the output itself. The reads are
`outputs_of::<Contract>()?.entity::<Role>()`, `DecisionReader::prior_output` and
generated-output reconstruction's `entity::<Role>()`. An at-most-one role may be
left unbound, and the same reads return an `Option`, `None` when the commit left
the role unbound. Absence is a value, never a denial. Binding any fixed role a
second time is refused with `DuplicateOutputRole`. The cardinality is part of
the schema's canonical identity and of its portable and archived descriptions,
so changing it changes the installed schema. An optional single output is always
an at-most-one role, never a family with a minimum of zero. A producer names an
exactly-one role because a commit may omit an at-most-one role.

Generated-output reconstruction can contain newly generated children and preserved
roots. `output::<Role>()` and `output_member::<Family>(suffix)` return
`WorthQueryReconstructedOutputEntity::Generated` or `Retained` from the installed
correspondence. Generated handles claim the exact suspension manifest and admit
field reconstruction. Retained handles carry only the exact live identity and
kind outside that custody and admit relation endpoints. Reconstruction entry
validates preserved identities against the owner-admitted suspension basis;
restoration still requires the complete generated manifest and fresh publication
admission. Retired roles are refused. The narrower `entity` and `member` methods
remain available when a consumer requires created payload. An all-retained current
output has nothing to suspend: `NoGeneratedPayload` is a typed no-effect
qualification, and its current read surface remains available.

Bindings whose result cardinality follows the authored topology declare
families. A family is a marker type whose
`WorthQueryApplicationOutputRoleFamily` impl names the schema, the contract, the
entity marker, the member-name `PREFIX`, the allowed `POSTURES` and the
`MINIMUM` member count. The contract lists its derived `DESCRIPTOR` in
`ROLE_FAMILIES`. A handler binds each source-derived member by its suffix, as in
`candidate.create_member::<CreatedVertices>(&key, &created)?`; `preserve_member`
and `retire_member` work the same way. Readers name the family and the action,
as in `outputs.member::<CreatedVertices, WorthQueryCreateOutput>(&key)` on the
view `outputs_of` returns, or read the whole family with
`outputs.family_entries::<CreatedVertices>()`. Members are
exactly-one. A family the contract does not declare exactly as used, or an
action outside the family's postures, fails to compile. The suffix is run-time
data, so an empty, ambiguous or oversized member name is refused when it is
named.

Query keeps run-time checks only where the types cannot carry the contract.
A stored receipt carries no contract type, so `outputs_of::<Contract>()` refuses
a commit made under another contract with `ForeignContract`; reads on the view
it returns are checked at compile time. A family member's committed action
is data, so reading it with another allowed action is `ActionMismatch`. Portable
and readmitted forms are validated when admitted. Typed uses are checked again at
run time as defense in depth. Role names describe correspondence; the platform
resolves persistent identity.

`committed_changes()` provides the exact `commit_reference()`, an
`entity_changes()` iterator of `(EntityId, RecordStructuralChange)`, and native
`lineage_events()`. Its constructor and canonical artifact are private; the view
exposes no field payloads or mutation authority. The
[replacement journey](../worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/proof/output_correspondence.rs)
demonstrates preserve/create/retire roles, exact entity-affinity denial,
same-commit lineage, readback, rejection, and receipt recovery. Receipt clones
and idempotent recovery retain the observations without recreating the single-use
performed product-change capability.
The [cycle publication journey](../worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/proof/publication.rs)
demonstrates variable source-derived create roles through the installed public
contract and typed post-commit projection.

The executable configuration and resource setup live in
[consumer installation](../worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/installation.rs),
with contribution inventory, ownership, and handler-completeness denials in
[contribution denials](../worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/contribution_denials.rs).
The synchronous application foundation, branch-local program evolution, and
authored workflow definitions (see the authored workflow example above and the
[workflows guide](../../docs/foundations/workflows.md)) are
available through this facade. An installed inbound source can complete the
exact external-effect owner; `await_inbound` reads that result on fresh
workflow advance. No callback or resume message advances an instance itself.

## Branch-Local Program Evolution

This section uses MemoryOnly. Durable branch creation, retirement, and history
disposal publish through World's authoritative journals on Directory Homes;
crash-recovery qualification for interrupted Directory program transitions
remains under the owners named above.

One host may roster multiple validated application programs over the same
installed native contracts. A request enters the public path with
`application.request(&principal, &scope).on_branch(branch).programs()`:

<!-- illustrative -->
```rust,ignore
// Illustrative: not compiled.
let programs = application
    .request(&principal, &scope)
    .on_branch(branch)
    .programs();
let inspection = programs.inspect()?;
let requirements = programs.compare(&target_revision)?;
let prepared = programs
    .adopt(&requirements)
    .prepare(maximum_selection_work)?;
let outcome = prepared.publish();
```

Migrations, workflow dispositions, and every outcome are shown with real code
in [Build an Application §7](../../../../docs/build-an-application.md#7-adopt-a-new-program-on-a-branch).

Inspection and semantic comparison are descriptive. Preparation consumes exact
branch, source-program, target-support, target-rule, migration, resource, and
custody evidence. Only World's performed publication changes the branch's
selected program. Unpublished outcomes retain exact recovery authority; raw
revision text, a World handle, or a receipt cannot substitute for it.

`application.branches().program_adoption_coverage(...)` issues bounded live
coverage for explicit non-atomic broader adoption. The caller may order that
exact set, but cannot add branches or claim rollback of a performed prefix.
Support removal is separate:
`WorthQueryProgramApplicationRuntime::retire_program_support` succeeds only
after current branches, retained interpretations, and mandatory custody reach
zero, and its inventory reports stable retained program bytes.

## Output Demand, Exact Observation, And Live Reads

An installed producer binding associates one declared output family with an
operation, output role, applicability table, required invariants, and resource and
reuse policies. Its provider supplies typed operation input, idempotency, and finite
work and retained-byte demand. Conditional contribution bindings can attach actual
output-readiness delivery to the producer's performed publication, so source
success alone does not imply output readiness.

Application code starts bounded synchronous work with
`request.demand(demand).controls(controls).start()`. Calling
`advance(&fresh_request)` yields `Pending` or `Settled`; settlement exposes its
receipt, observed source, exact read observation, and readiness delivery. The
handle exposes owner notifications and must be closed when its interest ends.
Source drift returns `Superseded`, and installed applicability must select exactly
one producer.

Current reads use `request.query(intent).execute()`. Exact reads use
`request.retain_read()` followed by
`request.at(&observation).query(intent).execute()`, with fresh principal and scope
admission against the retained occurrence. A live-capable query opens with
`request.query(intent).subscribe(WorthQueryApplicationLiveLimits::bounded(...))`;
each `next(&fresh_request)` rechecks the application and branch before delivery,
and `close()` releases the lease. Retained requests cannot open live subscriptions.

Published rows expose `observed_sources()`. Mutations whose bindings require exact
source evidence call `.expect_source(observed_source)` before idempotent execution.
The source-local comparison rejects missing, foreign, retired, ABA-changed, or
changed sources while allowing sibling edits outside the recorded footprint.
Sibling membership and selector-field changes can still invalidate that footprint.
When a handler reads a current output, Query merges its retained source facts
with the admitted query facts. Adjacency reads at the same native structural
revision combine their endpoint coverage and comparison limits; different
revisions still deny the attempt. A producer's own relation writes are rebased
at the committed snapshot before becoming reusable output evidence.
Bindings with input-selected subjects implement `expected_source_parameters` so
the same Query boundary rejects mismatched selectors for rows, result sets and
framework producers. A source query's type alone does not bind its parameters to
the mutation input.

## Dependent Managed Pair Reads

Cold pair reconstruction has two read topologies. When both scopes are known
before reading, prepare `WorthQueryDerivedPairReadPlans::new(first, second)`
and call `reconstruct_managed_derived_collection_pair`. For plans admitted on
a shared native read loan, use `WorthQueryDerivedPairReadPlans::in_batch`;
Query checks each issued item against that exact loan before dispatch.

When the second scope comes from the first observed row, use
`reconstruct_managed_derived_collection_pair_dependent_in_batch`. Its two
callbacks receive a `WorthQueryDependentPairReadContext`. Each callback resolves
its local scope, admits one ordinary plan using the issued advancement phase,
and calls `read.execute(plan)` before those local borrows end. Query keeps the
result, executes both branches on the calling thread, and holds their native
loan claims through link/source validation and projection:

<!-- illustrative -->
```rust,ignore
// Illustrative: not compiled.
let execution_request = phase.checked_execution_request_for(runtime.product_runtime())?;
let keys = runtime.reconstruct_managed_derived_collection_pair_dependent_in_batch(
    execution_request,
    &view,
    &product,
    &membership,
    members,
    &batch,
    |member, read| {
        let identity = resolve_member(member)?;
        let plan = admit_first(&phase, &identity, &batch)?;
        read.execute(plan)?;
        Ok(())
    },
    |first_row, read| {
        let identity = resolve_linked_scope(first_row)?;
        let plan = admit_second(&phase, &identity, &batch)?;
        read.execute(plan)?;
        Ok(())
    },
    first_link,
    second_link,
    project,
)?;
```

Inside host advancement, carry that admitted request or narrow its active lease
with a genuine child. A separately created request has unrelated custody and is
refused before reconstruction.

The two plans must name the registered public queries at the selected product's
exact native basis and use the same authenticated request scope. The first
query's scope and source root must equal the membership root; the second may
read a distinct linked root. Domain link projections must agree. Query validates
both row and result-set provenance, visits roots in EntityId order, and installs
one image only after all pairs and the final request/currentness check succeed.
Wrong plans, scopes, links or loans, cancellation, expiry and resource exhaustion
preserve the existing image; observing a newer product may first make it cold.

Read work is charged to both the shared read allowance and the caller's execution
request as it occurs. Owner staging and final image custody retain their existing
Query and Execution owners. This cold serial journey does not establish parallel
worker equivalence or replace warm reconciliation and entry refresh.

## Typed Handler And Invariant Access

For literal guards and assignments on required scope fields, prefer an
[executable scope-field body](../../docs/authoring/scope-field-operation-bodies.md).
Attach its completed typed body to the operation definition, bind that schema
into program authoring, and call `setup.operation_body::<Binding>()`. Query owns
the installed values and native execution; ordinary handler registration cannot
replace them. This bounded form does not yet cover creations, general expressions,
audit construction, requirements or command composition. Advanced handlers remain
honest advanced operations, not a way to claim those missing declarative joins.

Installed mutation handlers use `DecisionReader` for tracked typed field and
relation reads and `CandidateWriter` for the one reserved effect program. The
writer exposes create, initialize, write, link, unlink, delete, emit, and output
role operations. Existing entities without a domain identity field cross the
phase boundary through `DecisionReader::mutation_target` and
`CandidateWriter::projected_entity`; Query checks the installed projection
authority and completed attempt read set before returning a program-affine target.

For a variable prior carrier, `DecisionReader::field_with_predecode_admission`
admits owner work/storage on its original borrowed scalar before the declared
decoder runs. Its callback also borrows the same request checkpoint. See
[Tracked scalar predecode admission](docs/scalar-predecode-admission.md) for the
typed outcomes, allocation responsibility and staging complexity contracts.

For repeated equality predicates on one declared target, call
`DecisionReader::prepare_entity_selection(field)` once, then
`select_entities_prepared(&prepared, value, candidate_limit)` or
`resolve_optional_entity_prepared(&prepared, value)`. The opaque token retains
the selected native root and installed index generation. It belongs to that
exact runtime, snapshot, schema binding and operation admission; it grants no
latest-head authority. Every value still performs its exact native comparison
and retains a complete membership or absence predicate for commit and recovery.
Each call uses the current reader's cancellation, deadline, allocation policy
and finite selection/work contract. Preparation changes no installed declaration
or serialized source-fact meaning. Native temporary comparison-key and result
buffers retain their existing allocation ownership; the token does not claim
physical admission of those buffers.

Invariant factories resolve installed typed field and relation bindings. Their
proposed and committed views expose decoded fields and complete bounded relation
traversals while enforcing binding, prepared scope, entity kind, declared access,
and work budgets. Invalid values, missing required fields, and truncated traversal
are typed denials rather than empty successful observations.

Certification cost observations are intentionally exposed by
`worth-query-cert-replay`, not this host facade. Ordinary host code cannot turn those
diagnostics into execution authority.

## Ordinary Typed Query Entry

Declare each application read as an `ApplicationQueryBinding<Schema>`. The
binding owns its input binding, installed query, parameter and result bindings,
exact principal mapping, scope rule, stable identity, and finite result and
work ceilings. Register it with
`application_query_binding::<Binding>()` during schema authoring. Installation
then exposes the complete contract through
`installed_query_binding::<Binding>()`.

Application callers use the binding indirectly through its typed intent:

<!-- illustrative -->
```rust,ignore
// Illustrative: not compiled.
use worth_query_host::facade::application_entry::WorthQueryApplicationRequestExt;

let request = application.request(&external_principal, &request_scope);

let first = request
    .query(AccountActivityRequest::new(account_id))
    .execute()?;

let second = request
    .query(AccountActivityRequest::new(account_id))
    .execute()?;
```

The request borrows authentication and request-scope evidence but selects no
World state. Every `execute()` starts a fresh attempt: it selects the current
World product, resolves the authenticated principal through the binding's
installed mapping, resolves the declared scope, admits and executes the exact
installed query, and returns a `WorthQueryPublishedApplicationResult`.
Reusing the request therefore observes later lawful publications rather than
retaining an earlier selection.

Ordinary query bindings declare result cardinality, not engine cost arithmetic.
The installed `WorthQueryApplicationQueryResourceProfile` controls simultaneous
graph work through `with_maximum_concurrent_graph_work(NonZeroUsize)`.
It supplies no per-query work or byte estimate. Native execution still observes
the request's cancellation and deadline.

Callers can narrow result cardinality before execution, using a `NonZeroUsize`:

<!-- illustrative -->
```rust,ignore
// Illustrative: not compiled.
let published = request
    .query(AccountActivityRequest::new(account_id))
    .limit_results(maximum_results)
    .execute()?;
```

Exceeding the installed binding's result ceiling returns a typed `Limit` denial
before World selection or provider work. Other denial kinds preserve the failed boundary:
binding installation, product selection, principal resolution, scope
resolution, admission, or execution.

## Installed Domain Use

Host code may:

- install portable domain packages, application schemas, typed queries, and
  typed operations;
- register the exact providers and lower-runtime adapters required by installed
  meaning;
- obtain the installed application and domain handles;
- resolve authenticated principals through installed principal bindings;
- admit application queries and operations through current capability,
  purpose, disclosure, conflict, and graph-obligation evidence;
- execute managed provider sessions and consume typed terminal outcomes;
- consume fresh, recovered, partial-effect, and indeterminate commit outcomes;
- publish governed results and closed application-aftermath posture;
- bind an exact host predicate provider, named clock, and authoritative
  temporal-intent reconstruction contract before application-runtime
  publication;
- submit typed observations through a runtime-bound clock port while Signal
  owns wake eligibility and Query freshly admits the installed operation;
- reinstall derived temporal wakes from current authoritative domain truth and
  inspect non-authoritative lifecycle, work, and provenance evidence;
- inspect base-binding, complete runtime-installation, and fresh-admission
  canonical work through the carried clock, runtime-inspection, and provenance
  surfaces;
- dispatch declared external effects only from co-committed outbox facts;
- install an inbound verifier for the exact declared operation, receive through
  `facade::application_entry::WorthQueryApplicationInboundOccurrencesExt`, and
  continue accepted custody within its installed work limits;
- inspect, resolve, safely retry, dispose, or expire an exact receipt-bound
  runtime recovery handle;
- admit reconciliation or compensation against exact owner authority without
  claiming that Query executes the corrective effect;
- run ordinary installed workflow re-execution;
- inspect trace-bound lineage and request sparse promotion from an exact
  carrying publication.
- inspect and adopt a rostered application program on an exact product branch,
  progress owner-issued branch coverage, recover unpublished adoption, and
  retire unused program support through typed custody inventories.

Use the [request and retained-operation guide](../../../../docs/capability-index.md#use-requests-and-retained-operations)
for submission, advancement, recovery and cleanup.


## Application Readiness For Editors

An editor or transport host that owns an installed primary-graph application
may inspect its current descriptive basis before presenting or submitting
work:

<!-- illustrative -->
```rust,ignore
// Illustrative: not compiled.
let readiness = application.inspect_application_readiness()?;
let optimistic_basis = readiness.basis_token();
```

The snapshot identifies the installed schema binding and current Query basis.
Query releases the inspection lease before returning it. The basis token is an
optimistic transport precondition only: it carries no query, mutation,
installation, or basis authority. Execution must still enter through the typed
Query application adapter, which performs fresh authorization, projection,
admission, and currentness checks.

## Related Docs

- [Build an Application](../../../../docs/build-an-application.md): the centerpiece guide
- [Programs And Adoption](../../docs/foundations/programs-and-adoption.md)
- [Workflows](../../docs/foundations/workflows.md)
- [Ordinary Application Front Door](../../docs/foundations/ordinary-application-front-door.md)
- [Capability Index](../../../../docs/capability-index.md): find the facade call for a task
- [Query Engine Architecture Map](../../docs/AI_README.md): engine-internal, for Query maintainers
- [Application Authorization And Emergency Elevation](../../docs/capabilities/application-authorization-and-emergency-elevation.md)
- [Canonical Graph Obligation Progression](../../docs/domain-capabilities/canonical-graph-obligation-progression.md)
- [Conditional Installed Operations](../../docs/domain-capabilities/conditional-installed-operations.md)
- [Application Aftermath, External Effects, And Recovery](../../docs/execution/application-aftermath-and-recovery.md)

Input capture uses the initiating request's native resources before moving any
original fields. Its refusal returns `(original_builder, owned_key,
WorthQueryOperationInputCaptureDenial)`; keep all three for retry. Success admits
one typed payload and shares its backing/charge through native input consumers.
Nested caller Clone heaps and allocator/Arc metadata retain their existing
contracts; this payload quote does not describe total heap or grant permission.

### Owning native capability commands

`application_entry` exposes `WorthQueryCapabilityCommand` from
`request.retain_capability_delegation_in_program(..)` and
`retain_capability_revocation_in_program(..)`. Move the original input and key
once; keep capture-refusal custody. Supply fresh requests to `advance` and
`close`, retain same-owner refusals, and use completed `close_with_evidence` to
transfer native Fresh/Recovered receipt evidence after cleanup. Commands are
not domain mutations and have no public execute/recover or clone escape.
See [owning capability commands](../../docs/foundations/workflows.md#owning-capability-commands)
for native replay and authority distinctions.

## Mixed workflow consumer

The [observable workflow journey](../../../../docs/build-an-application.md#67-capture-approve-archive-and-observe-one-workflow)
uses this facade for ordinary owning operations, current retained reads,
original-start reacquisition, independent history audit and native live marks.
`retain_current_read()` and subscription `close()` take no phase/request argument.
The first retains data; the second releases subscription custody. Neither grants
execution permission or settles operation cleanup.

Installed Query calls retain World close admission for their whole advancement.
This includes calls entered through a cloned ProductRuntime. Close refuses
before World sealing while such a call remains active; resume retains the same
Home service. Releasing the call permits owning close. This admission fence
alone does not establish bounded destruction of arbitrary installed payloads.

## Workflow configuration and Home custody

Install the workflow spec against the Home's actual installed schema and
program. Call `home.retain_workflow_spec(installed_spec, signing_owner)` before
cloning runtime handles. Registration uses the runtime's signing and coverage
admission. A refusal returns the original Home, spec and signing owner.

Use `home.workflow_vocabulary::<Spec>()` for foreground workflow requests.
For off-thread calls, take an ordinary owned session with
`session.into_owned()`. Inside `with_session` or `spawn_with_session`, borrow
`session.workflow_vocabulary::<Spec>()` from the same runtime as the request.
Register other rostered programs with `home.support_workflow_spec(..)` before
retaining runtime handles. The ordinary Home close protocol preserves the
configuration on refusal and releases owned sessions on close.

The existing Relational-only preview methods remain on the ordinary Home for
the branch custody and recovery courts. Phase 4/6 owns their cutover to
`home.branches()`.

A Directory workflow Home can close between completed steps and reopen with
its graph records, approvals and original logical keys preserved. Reinstall
workflow configuration and fresh signing authority, then reacquire current
locators through governed original-intent discovery. Progress and replay
retention reconstruct from the records. Configuration after open does not
supply a transition's target executable vocabulary retroactively. A program
transition killed after its durable intent resumes when the Home is reopened
with the same transition request; crash recovery remains uncertified.

A completion with a live durable `ProductUnpublished` original requires Home
reopen. Owning close can refuse while preserving the same serving Home; end
that Home's ownership and open the directory through Host. Readmission retains
the actual original Native effect. Advance its maintenance across physical
pending steps; it neither contacts the transport again nor grants live release
or continuation to the old recovery handle. A new mutation may answer
`ProductBasisStale` until the original completion is recovered. This is the
specified `ReopenRequired` route, not a crash-recovery certification.

## Recorded cleanup at the Home handoff

A failed application's native cleanup is a Query obligation, distinct from the
original business outcome. Retain its actual cleanup owner and retry it under a
fresh advancement phase on the owning thread. A successful native release is
recorded against the original Home-scoped obligation before close. Cleanup does
not report that the business mutation succeeded.

Inspect `home.primary_graph().managed_cleanup_obligations()` after reopening
through the ordinary Directory Home opener. Each row retains the original run,
exact failure kind, original World association when present, and recorded live
release. Use `discharge_managed_cleanup(&phase, identity)` to discharge the
logical cleanup; recover or retry the original business key through its ordinary
owner. Logical discharge never reruns a handler or publishes another effect.

Close refuses while any resource release remains unrecorded. If the process
ends with such a release outstanding, reopen preserves its typed pending
obligation; fresh empty resources cannot discharge it. That residual cold
release protocol belongs to C3. Affinity and completion inconsistencies remain
distinct and non-retryable.
