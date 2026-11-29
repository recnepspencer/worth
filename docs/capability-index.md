# Capability Index

Find the API for an application task, follow its usage guide, and compare a
worked example. Each entry identifies the facade that owns the operation and
the inputs, results or retained values needed to use it.

An application imports two crates only:

| Facade | Role | Shorthand on this page |
|---|---|---|
| `worth-query-decl` | Declare meaning: schema, operations, queries, capabilities, programs, workflows | `decl::` = `worth_query_decl::facade::` |
| `worth-query-host` | Install and run: requests, mutations, outputs, branches, workflows, recovery | `host::` = `worth_query_host::facade::` |

`host::declaration` re-exports the declaration modules, so a host crate can
reach `host::declaration::application_program::*` without a second import. Some
declaration macros (`worth_query_mutation_binding!`, `worth_query_capability!`,
`worth_query_policy!`) are on `decl::` only.

---

<a id="before-you-conclude-a-capability-is-missing"></a>

## Find a capability

Use these entry points to find an API and its worked use.

1. **Open the facade's API documentation.** Generate local rustdoc with the
   commands in
   [API Map §9](api.md#9-reading-the-reference-documentation-rustdoc).
   Browse the [Decl facade](../workspaces/worth-query/crates/worth-query-decl/src/facade.rs)
   and [Host facade](../workspaces/worth-query/crates/worth-query-host/src/facade.rs)
   to find the module that exports a name.
2. **Look up the task** in the [task index](#task-index) below.
3. **Search for a worked use** in the runnable examples and the reference
   application, which both use only the two facades:

   ```bash
   grep -rn "<name or concept>" workspaces/worth-query/crates/worth-query-certification/examples
   grep -rn "<name or concept>" workspaces/worth-query-bank-world
   ```

4. **Check the [known gaps](#known-gaps)** for the task's support posture.
5. **[Report a gap](#reporting-a-gap)** with the task, the facade names you
   checked and the specific behavior you need.

---

## Task index

### Program-typed Home and Session

Choose `worth_query_host::Home<P>` for a program that implements
`worth_query_host::InstallableProgram`. Open a memory or Directory Home with
`HomeConfig`, create a Session from an authenticated principal, and retire the
Home with a funded close policy. A refused opening exposes its typed diagnosis
through `HomeOpenPhase` and keeps its retry or close custody with the owner.

| Task | Entry point |
|---|---|
| Inspect and maintain physical storage | `home.storage()` for blobs, scrub, reclaim, frontier retention, residency and Native MVCC counters |
| Inspect installed branches and fork retained history | `home.branches()` for branch inventory, retained forks, previews and program adoption. Start from an observed basis with `.open_exact_history(execution, &basis)`. Use `.prepare_exact_history_page(execution, &cursor)` and accept it on that cursor to advance one parent. |
| Receive or maintain signed callbacks | `home.inbound()` for installed completion, receive, bounded maintenance and the next cleanup wake (the deadline type is `worth_query_host::MonotonicDeadline`). Use `.authenticate(..)?.correlate()?.accept()?.execute(..)` for staged receipt and `.cleanup_completed(..)` for bounded expiry of settled message custody. |
| Read the canonical publication journal | `home.streams().performed_publication_page(..)` |
| Compose mutations sharing an advancement | `session.batch().edit_envelope(..)` or `session.batch().runtime_stages(..)` |
| Group edits on an isolated preview | `session.workspace().begin_gesture(..)` lends a Session on the gesture branch. Cancel it or hand the exact preview to the Home operator for adoption. |
| Traverse a disclosed self-relation | `session.graph().walk(..)`, `.closure(..)` and `.reaches(..)` |
| Open or poll live reads | `session.live()` for effect deltas, whole-result subscriptions and managed-index watches. `.watch_governed(..)` re-admits its grant on refresh and withholds cached rows after revocation. |
| Attach an installed workflow | `home.workflow_installation::<Spec>(..)` verifies the spec against the installed program. Bind the signing owner to `home.installed_schema()`, attach it with the checked spec using `home.retain_workflow_spec(..)` and look it up with `home.workflow_vocabulary::<Spec>()`. |
| Close under the caller's stop controls | `home.close_with_policy_in_scope(policy, &scope)` or `home.close_with(options)`. Admission or interruption returns the program-typed Home. A later close refusal retains the original close custody. |
| Read persistent names | `session.naming().read(intent)` runs the installed query with its authored name projection and the Session's normal read disclosure. |
| Shape disclosed rows | `session.collection().summary(..)`, `.rollup(..)` or `.derived(..)` shapes one admitted query under the same execution budget. |
| Run an installed workflow or resource request | `session.workflows().with_request(..)` or `session.resources().with_request(..)`. Close a single resource occurrence with `session.resources().close_occurrence(&mut handle)`; a pending occurrence follows its installed cancellation policy. |
| Inspect a clock, catch up a schedule, or execute computation | `session.schedule().next_wake(..)`, `session.schedule().catch_up_until::<Binding>(now, policy)`, `session.compute().dry_run(..)` or `.demand(..)`. Turn an admitted demand into an owned continuation with `.into_continuation()` and advance it through `session.compute().advance_demand(..)` under a fresh request after cancellation. |
| Inspect governing facts or progress retained recovery | `session.authority()`, `session.audit()` and `session.recovery()` |
| Fund a command with the Session's installed program and principal binding | `session.authority().with_command::<Model, _>(..)` lends a request and its live advancement to the command. |
| Open portable program archives | `worth_query_host::packages` |

### Unified Application DX Quick Reference (Target DX #1–#8)

| Task | Primary Entry Point | Facade | Notes |
|---|---|---|---|
| Declare schema, records, relations, rows, actions & program in one block | `#[derive(WorthQuerySchema)]`, `#[derive(WorthQueryRecord)]`, `#[derive(WorthQueryRelation)]`, `#[derive(WorthQueryRow)]`, `#[derive(WorthQueryAction)]`, `worth_query_application_program!` | `decl::`, `host::` | `#[derive(WorthQueryRow)]` binds directly as `result = MyRow` on `#[derive(WorthQuery)]`; `worth_query_application_program!` accepts `managed_indexes: [...]` |
| Declare filtered, optional-param, related-absence & live queries | `#[derive(WorthQuery)]` (`where_equal`/`where_not_equal`/`where_lt`/`where_lte`/`where_gt`/`where_gte`, `where_optional`/`*_optional`, `where_no_related`/`where_related_exists`, `root_path`, `order_by`, `managed_index`, `live = whole_result`, `live = effect(Effect, row_key = Row::key(), payload_key = ..)`, governed `disclosure = access::disclosure(), disclose_by = access::scope_view()`) | `decl::` | Exact-type nominal witnesses reject `Deref` wrappers (`Box<T>`); zero string field names |
| Open or reopen a persistent Directory Home in one call | `WorthQueryApplicationHome::open_directory(&path, WorthQueryHomeConfig::desktop_default(build))`, `home.open_disposition()`, `home.close_clean()` | `host::` | Explicit finite execution policy (`DEFAULT_HOST_EXECUTION_POLICY`, ceiling `DEFAULT_HOST_EXECUTION_WORK_CEILING` = 2³² sized for reopen reconstruction of the default retention window); distinguishes `Created` vs `Opened`; preserves recovery custody on refusal |
| Run actions, typed queries, live subscriptions & managed-index watches | `let session = home.session(&me);` → `session.run`, `session.run_with_key`, `session.run_governed`, `session.query -> Vec<Row>`, `session.subscribe -> WorthQueryTypedLiveSubscription`, `session.subscribe_owned -> WorthQueryOwnedLiveSubscription` (no Home borrow: store it beside the Home in a GUI `App`; closing or retiring the Home on the thread that opened it closes it, after which `refresh` refuses `Closed`; its lease is thread-pinned, so a Home retired on another thread refuses until the subscription is dropped or `refresh_owned` through the detached session closes it), `session.into_owned() -> WorthQueryOwnedSession` (a `'static`, `Send + Sync` session with no Home borrow: `owned.run`, `owned.query`, `owned.subscribe`, `owned.with_session(|s| ..)` for the full API, `live.refresh_owned(&owned)`; closing or retiring the Home on any thread releases it and calls refuse `HomeClosed`), `session.snapshot() -> WorthQuerySessionSnapshot` (several typed queries at one pinned committed basis: `snapshot.query`, `snapshot.selected_commit()`, released on drop), `session.watch`, `session.ensure_index_ready(intent)` / `session.ensure_default_index_ready::<Query>()` | `host::` | Re-admits principal and grants fresh every call; restart-safe auto keys; bounded finite defaults (`with_policy` / `with_budget` / `on_branch`) |
| Consume effect-routed Query changes | Open `session.subscribe_changes(intent)` for an installed effect-live query. Advance with `session.next_change(&mut cursor)` and inspect `cursor.acknowledged_resume_basis()`. | `host::`, `host::application_entry` | Each advance runs under a fresh session request and delivers the affected projected row. Equivalent readers share a Bridge window and acknowledge their own commit prefix. Overflow signals that the cursor needs to be reopened. |
| Choose worker placement for a Home and session | Set `WorthQueryHomeConfig::with_execution_placement(ExecutionPlacement::Parallel { max_workers })` with a process execution authority, then select a session bound with `session.with_placement(...)`. `ExecutionPlacement::Serial` selects one worker. | `host::` | Placement preserves the current work and memory ceilings and determinism. Session admission enforces the installed limit. |
| Fork, compare, observe and settle a preview | `home.fork_preview(label, PreviewMode::RelationalOnly)`, `lineage.compare_preview_to_main::<History, _>(&session, &preview)`, `session.subscribe_preview(&preview, intent)` | `host::` | Memory Homes support `RelationalOnly`, `SignalOnly`, `Both` and `ReadOverlay`. Directory Homes support `RelationalOnly` and `ReadOverlay`. `preview.branch()` supplies an editable branch when Relational is forked. Close live observation before `preview.discard(&home)` or `home.adopt_preview(preview)`. Adoption requires the exact expected source, refuses read overlays, and moves the World root. Directory Homes reopen on the adopted branch. |
| Close a Home with the caller's stop controls | `home.close_with_policy_in_scope(policy, &scope)` | `host::` | Validates work, memory, workers and determinism against installed policy. Memory and Directory Homes close through their original World. Resume after admission refusal preserves owned sessions, subscriptions, commit watches and retained bases. A sealed close retains its continuation, and retirement reports the exact phase and typed cause. |
| Inspect or manage the Home's installed World | `home.installed_product_branches(&request)`, `home.trace_product_branch_ancestry(&request, occurrence, limit)`, `home.inspect_world_retention(&request, &key)`, `home.performed_publication_page(&request, after, limit)`, `home.close_blockers(&request)` | `host::world_management` | Inventory is descriptive. `observe_installed_product_branches` retains exact bases for `fork_retained_branch`. Retained forks admit the exact retained Relational source and the original exact Signal source. Directory creation also admits the program of the selected source. |
| Inspect or settle World and Store custody | `home.inspect_world_effects`, `home.continue_world_effects`, `home.checkpoint_port()`, `home.historical_basis_store`, `home.recover_persisted_historical_basis_catalog` | `host::world_management` | Supply the caller's execution request for inspection or settlement. The checkpoint port borrows Store's selected checkpoint owner. Directory close settles result-snapshot cleanup through Store. Directory Homes expose Store-backed whole-frontier pins through `home.storage().frontier_pins()`. Memory Homes require a World-installed retention owner. |
| Walk a disclosed relation with depth and node bounds | `session.bounded_relation_walk(WorthQueryRelationWalkRequest { ... })` | `host::connectivity` | Walk follows the declared direction of a complete self-relation over the governed query's selected roots. The result carries original Query observations. Exceeding either limit returns a read refusal. |
| Inspect checked ordered-index summaries | `node.summary()`, `host::ordered_index::root_summary(&nodes, &control)` | `host::ordered_index` | Read the stored pruning summary through metered access to the tree's checked root. An empty tree returns `None`. |
| Manage an installed async resource under a session | `session.with_resources(\|resources\| ...)`, `session.admit_read_access::<Binding, _, _, _>(&access)` | `host::primary_graph` | The resource callback uses the session's principal, branch, cancellation, deadline and execution budget for start, advance, revalidation, retained results and discharge. Return a prepared writeback from the callback and commit it through the Session writeback authority. |
| Author portable temporal conditions | `TemporalConditionSpec::{after, at_or_after, debounce, throttle, stale_after, interval}`, `IntervalAnchor`, `MissedTickPolicy` | `host::temporal_contribution`, `decl::conditional` | Install against the declared named-clock binding. Intervals carry their anchor and missed-tick policy. |
| Commit a derived patch through a governed action | `session.truth_writeback_authority(map, is_unchanged)`, `authority.writeback_resource(&prepared)`, `authority.writeback_conditional(&prepared, feedback)` | `host::writeback` | Stage from an admitted Resource Result or a computed source retained by `clock.observe_for_writeback(...)`. The adapter admits the current principal and capability on the canonical root, uses the action's idempotency binding and invariant lane, and returns Bridge causality evidence. `take_uncommitted()` retains Query settlement custody if publication stops after preparation. |
| Keep one desktop session valid for the life of the process | `let session = home.local_session(WorthQueryLocalProcessPrincipal::new(identity, Audience, Method, lifetime)?, &clock)?;` (optionally `.into_owned()`), or `home.session(&me).with_principal_renewal(source)`; pass `session.current_principal()` (the renewed proof) to Home calls that take a principal with any `WorthQuerySessionPrincipalSource` (an admitted local-process adapter is one) | `host::` | Renews the proof once it enters the last quarter of its lifetime, shared by clones and owned sessions; an expired proof refuses as `WorthQueryRefusalCategory::SessionExpired` (retryable, never `PermissionDenied`), and a live refresh with an expired proof refuses `SessionExpired` without ending the subscription (its snapshot is withheld until a fresh poll confirms or replaces it) |
| Commit and read without blocking a UI thread (no async runtime) | `owned.spawn_run(intent)`, `owned.spawn_query(intent)`, `owned.spawn_with_session(\|s\| ..)` on a `WorthQueryOwnedSession` → `WorthQueryPending<T, D>`: `is_ready()`, `try_take() -> Option<Result<T, WorthQueryBackgroundDenial<D>>>`, `wait()`, `wait_timeout(d)`, `.with_waker(\|\| ctx.request_repaint())` | `host::` | Calls run in order on the session's one call worker (bounded queue `DEFAULT_BACKGROUND_QUEUE_CAPACITY`; a full queue completes the handle `Busy` before running). `WorthQueryBackgroundDenial`: `HomeClosed`, `Denied(D)` (the ordinary typed denial), `Busy`, `Panicked` (contained; the worker keeps serving), `Stopped`, `AlreadyTaken`; a handle always completes, never hangs. The worker holds no runtime: closing the Home makes queued calls refuse `HomeClosed`, and a close during a running call refuses (retry) instead of blocking |
| Learn that anything committed, without polling queries | `home.committed_basis_version()` / `owned.committed_basis_version()` → `WorthQueryCommittedBasisVersion` (`changed_since(earlier)`); `home.on_commit(\|\| ..)` / `owned.on_commit(..)` → RAII `WorthQueryCommitWatchGuard` | `host::` | The version is one atomic load and changes after every commit to any branch of the Home (sessions, workflows, previews, raw requests, Directory and memory Homes) and never on reads; a reopened Home starts a new sequence. Callbacks run on the Home's one notifier thread after the commit, with no Host or Query lock held; close commits may share one call; a panicking callback is contained and stays registered; dropping the guard unregisters it without blocking; closing the Home stops the notifier and later `owned.on_commit` refuses `HomeClosed`; neither ever blocks retirement |
| Describe workflow waits, timeouts and graph boundaries | Use a definition's `on_timeout(&wait, &target)` after `await_inbound(..)`. For multiple definition brands under the same Spec, construct each with `ApplicationWorkflowDefinitionBuilder::<Spec, Graph>::new_branded(..)` | `decl::application_program` | The authored timeout edge carries `TimedOut` to a terminal node. The graph brand follows node references and expanded component ports. |
| Carry a governed history page position over a wire | `HistoryRefValue` parses and displays a `wh1_` value. Use `page.continuation()` with the retained cursor and a fresh governed history read | `decl::application_query`, Query execution | The retained cursor keeps its exact paired World and Native position. Resolving a reference requires fresh subject and metadata disclosure. Occurrence and continuation values are live-runtime references. |
| Observe when retained inbound cleanup is next due | `runtime.next_inbound_wake(&verifier)` | Query execution | Returns a deadline from the installed monotonic clock after a signed message's publication and delivery have settled. |
| Drive and observe workflows from a desktop UI | Open a `WorthQueryApplicationHome`, then call `retain_workflow_spec(..)`. Borrow `home.workflow_vocabulary::<Spec>()` for Home requests or `session.workflow_vocabulary::<Spec>()` inside `owned.with_session(..)` or `owned.spawn_with_session(..)` | `host::` | Snapshot reads observe their pinned commit. Close releases owned sessions. Support additional program vocabularies before retaining runtime handles. Reacquire instance locators through governed reads after reopening |
| Write a field from a hand-written handler without a discarded read | `reader.write_target(&entity)` (instead of `reader.mutation_target(&entity)`) in `OperationHandler::decide`, then `writer.write_field` / `write_optional_field` in `build_candidate` | `host::primary_graph` | Records the pre-image of every field of the target that the operation declares both readable (`read_fields`) and writable (`writes`), exactly as `reader.field` would, sealed with the decision: a competitor that commits a write to an observed field before the commit makes the attempt `Stale` (never a silent overwrite). Explicit because it widens the attempt's (and a later correction's) dependencies to all those fields; `mutation_target` keeps observing only what the handler read. A writable field not declared readable still refuses `UnobservedWrite` |
| Read a collection larger than its query's result ceiling | `session.query_page(intent, width, after)`, `snapshot.query_page(..)` (one consistent basis for the whole walk), `owned.query_page(..)` → `WorthQueryPage<Row, Intent>`: `rows()`, `has_more()`, `next_cursor() -> Option<&WorthQueryPageCursor<Intent>>`, `into_parts()`; `session.query` is unchanged | `host::` | Keyset pages in the query's total order (declared `order_by`, then row identity), each row exactly once, including across runs of equal keys; `width` is bounded by the ceiling, the collection is not. Each page considers every selected candidate's ordering fields, retains a bounded page of eligible keys, and materializes only the page. A `Many` exact-root or root-path query pages; a wider-than-ceiling page refuses `ResultLimitExceeded`, a non-`Many` query `CardinalityMismatch`, and a managed-index, orbit (anchor-forward order) or component (whole-set metadata) selection `RequestMode`; without a declared ordering pages follow row identity. The cursor is opaque (it may carry hidden ordering values) and typed by its query |
| Read a retained revision page by page and resume it after a restart | `home.retain_historical_basis(&session, label, HistoricalBasisRetentionKind::PinLease, schema, budget) -> RetainedRevisionReceipt`, `home.open_historical_query_cursor(&session, &execution, commit_id, root_semantic_commitment, intent, &schema, budget) -> HistoricalCursor`, `cursor.next_page(&execution, limit) -> HistoricalCursorPage` (`rows()`, `has_more()`, `checkpoint_token()`), `token.encode_wire()` (`whc1_...`), `home.resume_historical_query_cursor_wire(..)` / `resume_historical_query_cursor(..)`, `home.prune_historical_basis(&session, commit_id, budget)` | `host::`, `host::historical_cursor` | Each open or resume holds a reader loan under Store's reclaim fence; pages are charged to `historical_working_set_bytes` and bounded by `streaming_window_bytes`. A token resumes iff its basis is still retained; otherwise `HistoricalReadDenial::HistoryUnavailable` (`Disposition::Final`), never the current head. [Read retained history](application-home.md#read-retained-history-with-a-resumable-cursor) |
| Tell a missing key or a taken unique key apart from a broken rule | `denial.keyed_entity() -> Option<&WorthQueryKeyedEntityRefusal>` on `WorthQuerySessionRunDenial`, `MutationHandlerExecutionDenial` and `HandlerExecutionDenial` (also `WorthQueryEntityResolutionDenial::keyed_entity`, `WorthQueryApplicationCommitDenial::keyed_entity`): `outcome()` (`NotFound` / `AlreadyExists`), `entity()`, `field()`, `key()`, and `field_label()` for messages (the field in words naming its entity once: `Order` / `OrderOrderId` reads `order id`) | `host::`, `host::primary_graph` | A handler `resolve_entity` miss (also through an application error whose `source()` reaches it) and an unresolved scope key render `NotFound`; a unique-field collision renders `Conflict` with an "already exists" sentence; a scope key matching several entities renders an explicit "more than one item matches" sentence instead of the generic internal-defect one |
| Tell the user which business rule refused, without a UI-side precheck | Handler: `return HandlerResult::domain_refusal("lot_expired", "Lot 7 expired on 3 May.")` in `OperationHandler::decide` / `build_candidate` (body-denial contexts; any `Denial: From<WorthQueryDomainRefusal>`). Invariant: `type Refusal = WorthQueryDomainRefusal; type RefusalBinding = WorthQueryDomainRefusalBinding;` (`host::application_invariants`), return `Violation(WorthQueryDomainRefusal::new(code, message)?)`. Caller: `denial.domain_refusal() -> Option<WorthQueryDomainRefusal>` (`code()`, `message()`) on `WorthQuerySessionRunDenial`, `WorthQueryOwnedSessionDenial<..>` and `WorthQueryBackgroundDenial<..>` (`spawn_run`); `summary.domain_refusal()` on its `WorthQueryRefusalSummary`; `commit_denial.domain_refusal()` | `host::`, `host::primary_graph`, `host::application_invariants` | The code is 1–64 bytes `a-z` then `a-z0-9_.-`; the message 1–256 bytes, non-blank, no control characters, shown verbatim (`Validation`, not retryable). Both are checked before allocation and re-admitted on every decode (serde and canonical binding); an inadmissible reason is refused (`WorthQueryDomainRefusalDenial`), never truncated: from a handler it is an `ExecutionDenied` defect carrying the denial. Stock carriers: `WorthQueryOperationBodyDenial::DomainRefused`, `WorthQueryDomainRefusal` itself, `()`, `Infallible`; implement `WorthQueryDomainRefusalCarrier` for your own denial. Authorization, principal resolution and session expiry refuse before any handler or invariant runs, so `PermissionDenied` / `SessionExpired` never carry one; a refused invariant commits nothing |
| Show a refusal to an end user without leaking `Debug` | `use worth_query_host::facade::WorthQueryUserFacingRefusal;` then `denial.user_message()`, `denial.refusal_category()` (`WorthQueryRefusalCategory`), `denial.retryable()`; implement the trait for your own domain denial to make `WorthQuerySessionRunDenial<D>` readable | `host::` | Implemented for Home open/close/retirement/checkpoint, Home limits (`RuntimeWorldBudgetDenial`), build identity, local time zone, local-process authentication and adapter admission, program transitions, session run, live open and refresh, managed-index denials, catch-up and refused catch-up occurrences, shared access, previews, source custody, declined stop evidence, operation-close refusals (`WorthQueryOperationCloseDenial`, e.g. from `close_unexecuted`), and every audit and eligibility read (record history, workflow audit, causal timeline, as-of snapshot, source provenance, referenced-by, eligibility, rosters and authority inventories; W10C); an action's own `validate = ..` reason is shown verbatim; messages are fixed sentences with no type names, identifiers or paths; keep `{denial:?}` for logs |
| Explain why catch-up stopped on a refused occurrence | `report.refusal()` on `WorthQueryTemporalCatchUpReport` when `status()` is `OperationRefused`: `WorthQueryTemporalOccurrenceRefusal` with `kind()` (`WorthQueryTemporalOccurrenceRefusalKind::{UniqueValueTaken, ContextUnresolved, EffectRefused, CommitRefused}`), exact `cause()` and `terminal()`; `refusal.user_message()` via `WorthQueryUserFacingRefusal` | `host::temporal_contribution`, `host::` | Records the first operation-refused occurrence of the call; the refused occurrence committed nothing and stays due, and once the report is dropped the Home still retires cleanly (no retained cleanup or continuation); other stops (cancel, budget, authorization, backpressure) remain typed report statuses |
| Install conditional bindings (temporal rules) from the program block | `worth_query_application_program! { .. contribution: C { identity, members: [..], conditionals: Config { field: Binding } }, .. }` | `host::` | Generates `Config { feature, field }`, the conditional contract and configuration, and a `WorthQueryConditionalFeature<Binding>` root; no hand-written contribution or program traits |
| Declare a principal binding and its action context once | `worth_query_principal_binding! { pub P in Schema, mapping M => Owner { identity, status, target, principal: OwnerId = OwnerFacts::owner_id() } context pub Ctx { idempotency: u64 = .., denial: D } }`; admit a desktop owner with `WorthQueryLocalProcessPrincipal::admit(schema, clock)` | `decl::`, `host::admission` | Registers the binding as a schema member and implements `ApplicationBindingContext` |
| Declare a pure handler action without an operation body | `action name(Binding, Delivery, Handler) as Alias {};` inside a feature block | `host::` | Omitting `operation:` declares the operation pure (no external effect, no aftermath) |
| Share a scope remotely without hand-written codecs or program glue | `worth_query_scope_access! { pub mod access for Schema { context, scope: E => Key = Facts::key(), principal, mapping, reads } }` declares the typed grant records, read/watch capabilities and contracts, governed `access::disclosure()`/`access::scope_view()` and grant/revoke actions; a governed live shared read is one `#[derive(WorthQuery)]` with `disclosure = access::disclosure(), disclose_by = access::scope_view(), live = effect(Effect, row_key = Row::key(), payload_key = \|payload\| ..)` (the derive emits the live cause, the `ApplicationLiveQueryIntent`, the scope-key and whole-shape disclosure rules); a concrete-schema `worth_query_effect!` registers itself as a contribution member; `worth_query_shared_access! { program P for Schema { access (identifier or module path), scope?, payload, query, row, owner } }` binds remote access; `worth_query_remote_codec!(Row { field, .. })` derives wire codecs | `host::`, `host::shared_access` | Grants are typed end to end (`ScopeAccess`, `ScopeGrantAction`, `ScopeGrantPurpose`, `ScopeGrantDisclosure` identity bindings) with no access strings; grant/revoke idempotency keys derive from the grant identity (`scope_grant_idempotency_key`), so restarted owners never reuse durable keys; strict field-wise wire format refusing malformed and trailing bytes. The explicit `read`/`watch`/`grant`/`revoke` form remains for custom grant schemas |
| Ask who may act, fact-free ("may I approve?", eligible approvers/assignees) | `let q = WorthQueryEligibilityQuestion::new(Context, Ability::reference(), Facts::key(), key);` then `session.eligibility(&q) -> WorthQueryAbilityEligibility` and `session.eligible_among(&q, Disclosure::reference(), &candidates) -> WorthQueryEligibilityRoster` (`.eligible()`, `.verdict(&identity)`); `snapshot.eligibility` / `snapshot.eligible_among` report verdicts at the pin | `host::eligibility` | Same installed policy decision as admission, so verdicts agree with acting; mints no decision fact, commits nothing. Verdicts `Eligible`/`Denied`/`Unmapped`/`Disabled`/`Ambiguous`. Rosters need the asker's disclosure ability on the scope (`RosterNotDisclosed`); the asker is always admitted at the head. [Ask who may act](build-an-application.md#ask-who-may-act-without-acting) |
| Ask who may exercise a capability, from its installed contract (single source of truth with admission) | `let q = WorthQueryCapabilityEligibilityQuestion::of_request(Context, Cap::reference(), Op::reference(), &input)?` (or `::new(.., projection)`), then `session.eligible_for_capability(&q) -> WorthQueryCapabilityEligibility` and `session.eligible_among_for_capability(&q, Disclosure::reference(), &candidates) -> WorthQueryEligibilityRoster<WorthQueryCapabilityEligibility>` | `host::eligibility` | Runs capability admission's own observation (grant selection, currentness, validity at one trusted instant, composition, delegation lineage) and keeps only the outcome: `Eligible`, `Denied(WorthQueryApplicationAuthorizationExplanationCause)`, `Unmapped`/`Disabled`/`Ambiguous`. Disabled assignments, revoked/expired grants and inactive extents refuse both identically. Same disclosure gate as ability rosters; elevation-only capabilities refuse `CapabilityRequiresElevation`, and a capability paired with an operation it is not installed on refuses `CapabilityNotInstalled`. A recorded-actor rule has no workflow actor in a fact-free question, so its verdict is `Denied` (the inventory reports `RequiresRequest`). Head only, structurally: validity is judged at the call's trusted instant, so neither snapshots nor retained requests offer capability eligibility or authority inventories (ability eligibility stays snapshot-capable). W10A/W10C | [Ask who may exercise a capability](build-an-application.md#ask-who-may-exercise-a-capability), [court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/standing_grant_dx/capability_eligibility.rs) |
| Explain a principal's authority on a scope (audit inventory) | `session.explain_principal_authority(&WorthQueryAuthorityQuestion::new(Context, subject, Facts::key(), key, Disclosure::reference())) -> WorthQueryAuthorityInventory` (`.entries()`, `.allowed()`, `.verdict(&authority)`); `role_authority(role)` for a role's abilities | `host::eligibility` | Every installed ability on the scope entity (allowed `through` the policy paths that held, or denied) and every fixed-target capability (admission's observation: allowed through its grant path, or denied with its explanation cause); other capabilities report `RequiresRequest`. Disclosed only to a holder of the disclosure ability at the head; fact-free. One trusted instant judges every capability entry; identical allowing relation chains are listed once. W10A/W10C | [Explain a principal's authority](build-an-application.md#explain-a-principals-authority), [court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/standing_grant_dx/authority_inventory.rs) |
| Onboard runtime users as principals | `worth_query_principal_registry! { pub mod accounts for Schema { context: Ctx { idempotency, denial }, principal: P => PKey = PFacts::id(), directory: D => DKey = DFacts::key(), onboarding: Ability } }`; add `accounts::RegistryMembers` and the `OnboardPrincipal` / `SetPrincipalStatus` actions; `session.run(accounts::OnboardPrincipal { directory, identity, principal })` | `host::` | Account identity is declared `unique` (a duplicate mapping is structurally impossible); onboarding requires `onboarding` on the directory; status changes are confined to the account's own directory (others refuse `IdentityNotOnboarded`, like an unknown identity); typed refusals via `WorthQueryPrincipalRegistryRefusal::of`; seed with `accounts::seed_principal(graph, installed, directory, key, id, identity, status)`. [Onboard principals](build-an-application.md#onboard-principals-at-runtime) |
| Gate a query and each of its pages by an ability | `#[worth_query(ability = ReadDocuments::reference())]` on `#[derive(WorthQuery)]`, with `worth_query_ability!` + `ability_policy` paths | `decl::`, `host::` | Ability and query share one scope type (mismatch does not compile); missing ability refuses `PermissionDenied`; every `query_page` (session or snapshot) re-admits the current ability, so revocation between pages refuses the next page. [Gate a query](build-an-application.md#gate-a-query-and-every-page-of-it-by-ability) |
| Classify a governed or installed-policy disclosure | `worth_query_disclosure_classification!(pub ProjectReadDisclosure)`, `ApplicationQueryDisclosureContract::governed_by(ProjectReadDisclosure, Cap::reference())` / `::installed_policy(ProjectReadDisclosure)` | `decl::`, `decl::application_query` | Classifications are declared types; a string classification does not compile |
| Decide who may act with ReBAC rules (roles at a site, levels, separation of duties) | `ApplicationAuthorizationPathBuilder::from_principal(User::reference()).forward(..).reverse(..).when(Facts::field().eq(v) / .ne(v) / .one_of(vs) / .lt/.le/.gt/.ge(v) / .eq_actor(UserFacts::id()) / .ne_actor(..)).allow(Scope::reference())` → `ApplicationAuthorizationPathSet`; `ApplicationAuthorizationRule::new().path(set).actor_is_not_target_of(CaseAuthor::reference())` (or `actor_is_not_source_of`); `schema.ability_rule(ability, policy, rule)`; queries keep `#[worth_query(ability = ..)]` | `decl::application_schema` | Allow conditions fail closed on absent or other-family values; `ne` lowers to `<` ∪ `>`; ordered comparisons compile only on `ApplicationOrderFaithfulBinding` (integers, `CanonicalDate`/`Time`/`Timestamp`); `eq_actor`/`ne_actor` compile only against the path's own principal; `actor_is_not_*` compiles only when the relation's `source_min`/`target_min` is at least 1. Declaration refuses deny conditions on optional fields or on fields of `Option<A>`, extension or `Exclusive<..>` case aspects, empty `one_of`, non-queryable fields, more than 16 lowered paths per authored path and rules with no allow path, as `ApplicationAuthorizationRuleDenial` naming the authored path. Equality-only paths keep their identities and archive bytes (extended paths use archive tags 3/4). Proved in `specs/lean/rebac_predicates/`. [Who may act](build-an-application.md#who-may-act-roles-abilities-and-rebac-rules) |
| Declare roles and abilities once and install the role matrix | `#[derive(WorthQueryVocabulary)] #[worth_query(identity = "..", bindings = Codecs)] enum Role { Reviewer = 1, .. }` (durable codes, identity binding, `ApplicationValueVocabulary`); `#[derive(WorthQueryAbilities)] #[worth_query(schema = S, scoped_to = Case)] enum CaseAbility { .. }` (markers in `case_ability::`); `impl ApplicationRoleMatrix<CaseAbility> for Role`; `schema.role_abilities(policy, \|ability, roles\| rule)` | `decl::`, `decl::application_schema` | One installed rule per ability over exactly the roles granting it; an ability no role grants refuses `RoleLessAbility { ability }` instead of installing a policy for nobody; ability identifiers are the variant names, as `worth_query_ability!` writes them |
| Declare a workflow's control capabilities and `WorkflowPosture::Control` bindings | `worth_query_workflow_controls! { schema, binding_context, input, result, denial, scope: E, field F = .., input.field, capability_context: pub Ctx = "..", grant: "action" for "purpose", controls: [pub Cap = "identity" { Op, Binding, Intent }, ..] }` | `decl::` | Writes each capability marker (`identity.v1`), control operation, binding (`identity.binding.v1` / `.handler.v1` / `.command.v1`), intent and capability request; the request reuses the grant's action and purpose literals. W10A: `grant: { action: Field => typed, purpose: Field => typed }` (vocabularies) adds `Ctx::grant_action()`/`grant_purpose()` contract targets; optional `context_slots: [Slot = Field, input.f]` and `reads: [..]` (`Ctx::declare_control_reads(schema)`). Bank's controls use it with byte-identical schema and wire identities. [Control bindings](build-an-application.md#62-install-the-workflow-vocabulary-once) |
| Declare a workflow read binding (subject, audit or definition read) | `worth_query_workflow_read_binding!(pub SubjectRead in Schema { identity: "app.subject-read.v1", capability: Cap, operation: Op, binding_context: Ctx })` | `decl::` | Implements `ApplicationWorkflowReadBinding`; input and codec are the operation's own, principal types the binding context's, so the read's admitted request cannot drift from its operation. W10C | [court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/workflow_birth_time_dx/disclosure.rs) |
| Declare authentication vocabulary | `worth_query_authentication_audience!(pub A)`, `worth_query_authentication_method!(pub M)`, `worth_query_principal_issuer!(pub I)`; `WorthQueryAuthenticationAudience::of(A)`, `WorthQueryAuthenticationMethod::of(M)`, `WorthQueryExternalPrincipalIdentity::new(I, subject)`, `WorthQueryLocalProcessPrincipal::new(identity, A, M, lifetime)` | `decl::`, `decl::authentication`, `host::admission::authenticated_principal` | Audiences, methods and issuers are declared types checked at compile time; adapters map verified credential issuers onto declared issuers |
| Parse, format & offset canonical civil dates and timestamps | `CanonicalDate::parse_iso`, `CanonicalDate::add_days`, `CanonicalDate::start_of_day_utc`, `Display` / `FromStr` / `Ord` on `CanonicalDate` & `CanonicalTimestamp` | `decl::application_schema` | Checked ISO-8601 parsing and overflow-checked day arithmetic returning `CanonicalTemporalTextDenial` |
| Get today's local calendar date without a UTC fallback | `host::local_calendar::WorthQueryTimeZone::load_system()?.today()`, `zone.date_at(instant)`, `zone.offset_at(instant)`, `WorthQueryTimeZone::from_tzif(bytes)`, `WorthQueryTimeZone::from_tz_variable(":America/Denver")`, `WorthQueryTimeZone::from_tz_environment(None)` (the platform default an unset `TZ` means), `WorthQueryTimeZone::from_windows_registry_query(text)`, `WorthQueryTimeZone::fixed(WorthQueryUtcOffset::from_hours_east(-7)?)`, `WorthQueryUtcOffset::date_at(instant)` | `host::local_calendar` | Safe RFC 8536 TZif (v1-v4) and POSIX `TZ` rule evaluation (DST transitions, southern hemisphere); resolves `TZ` like `tzset(3)` (`:` alone, like an unset `TZ`, is the platform default; `:name` is file-only; bare values fall back to a POSIX rule); the platform default is `/etc/localtime`, or on Windows the registry's current zone (`Bias`, `StandardStart`/`DaylightStart` as a yearly rule, read through `reg.exe` without unsafe code; the parser is portable); the system zone is read only in `load_system` / `from_tz_variable` / `from_tz_environment` (load once; strict RFC 8536 footer framing; 1 MiB zone-file cap); typed `WorthQueryLocalCalendarDenial`, never a silent UTC fallback |
| Judge caller-supplied dates against trusted admission time (anti-backdating, expiry, deadlines) | Handler: `reader.admitted_at()` on `DecisionReader`; commit invariant: `context.admitted_at()` on `WorthQueryApplicationInvariantContext` (both `Result<CanonicalTimestamp, WorthQueryRuntimeTimeDenial>`); convert with `WorthQueryTimeZone::date_at(instant)`. Pass an `Arc<ControlledTime>` to `with_authorization_time_source` on either Home builder and retain a clone to advance or step wall time. Use `WorthQueryRuntimeClock::new(sampler)` to install an existing `TimeSampler`. The default uses the system sampler. The same installed sampler supplies World deadlines, recovery ages and authentication admission | `host::primary_graph`, `host::application_invariants`, `host::local_calendar` | Read at most once per advancement from the Home's runtime time source; the handler, every edit-envelope stage, every commit invariant and worker observe that one instant (Relational carries it in the operation control, never persisted). Carried by actions, background calls, recurring firings, envelopes, undo/redo/corrections/reapplication, program adoption and the initial-state seed; raw platform commits (e.g. inbound-completion markers) refuse `SourceUnavailable`. Undo/redo/adoption are judged at the current instant, so judge written transitions, not untouched history. Reading it marks the decision as request context (never reused). [Trusted admission time](build-an-application.md#trusted-admission-time-in-handlers-and-commit-invariants) |
| Stamp a created row's `created_at` with trusted admission time (including workflow-enrolled births) | `creation.initialize_from_admission_time(Facts::created_at())` on a body creation (root, child or typed chain) targeting a required unitless `CanonicalTimestamp` field | `decl::application_schema` | One commit: the body reads the advancement's single settled instant, so handlers (`reader.admitted_at()`), every edit-envelope stage and commit invariants (`context.admitted_at()`) observe the identical stamp; no caller time, no second commit. Marks the decision request context (never reused). An unavailable time source refuses with `WorthQueryRuntimeTimeDenial` and writes nothing. Body record v45; signed creations, complete-content reuse, optional/zoned targets and existing-row assignment are refused | [Bodies: admission time](../workspaces/worth-query/docs/authoring/scope-field-operation-bodies.md), [Trusted admission time](build-an-application.md#trusted-admission-time-in-handlers-and-commit-invariants) |
| Declare standing (site/org/membership) grants with rooted revocation and UTC or local-date validity | `ApplicationCapabilityCurrentnessDefinition::standing(active, ApplicationCapabilityValidityDefinition::utc(from, until)? \| ::local_date(first_day, last_day)?).require_active(site_active)`, `ApplicationCapabilityDelegationDefinition::standing(grantee, provenance).forbid_self_grant()`, `WorthQueryHomeConfig::with_capability_calendar(zone)` | `decl::application_capability`, `host::` | No workflow, parent, grantor or delegation-limit fields; `require_active` revokes every grant whose resource path crosses an entity of that kind not holding the value, without touching grants; validity compares the one trusted admission instant (recorded as `admitted_at`); a local-date Home without a calendar refuses to open (`CapabilityCalendarMissing`); `forbid_self_grant` refuses any link of the admitted principal as grantee (`CurrentAuthorityDenied`, subject `self-grant:<relation>`). Tag 59 archive record; legacy contracts unchanged. Governed elevation stays epoch-only | [Standing grants](build-an-application.md#standing-grants-rooted-revocation-and-calendar-validity), [court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/standing_grant_dx/mod.rs), [proofs](../specs/lean/capability_grant_path/README.md) |
| Declare open grant validity windows | `ApplicationCapabilityValidityDefinition::unbounded()`, `::from(field)`, `::until(field)` (field type picks UTC or local-date) | `decl::application_capability` | An open side adds no predicate and never expires; a present side fails closed at the admission instant. Standing-only (`OpenApplicationCapabilityValidity` for workflow tenure); closed windows keep identity and archive bytes; Lean `validOpen` theorems. W10A | [Standing grants](build-an-application.md#standing-grants-rooted-revocation-and-calendar-validity), [court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/standing_grant_dx/open_validity.rs) |
| Declare a standing role policy as one table | `worth_query_standing_grants! { pub mod roles for Schema { principal, request, scope, context, provenance, grant: Record { holder, resource, role, purpose => v, active => v }, require_active: [..], work_budget, roles: [pub Cap / Op = role, utc(..) \| local_date(..) \| from(..) \| until(..) \| unbounded() (, allow path)?; ..] } }` then `roles::members(schema)?` | `decl::` | Markers, operations, request projections and standing contracts over the app's grant record, in its field types (vocabularies included); delegation forbidden, `forbid_self_grant`. Court grants.rs 307 -> 92 lines. W10A | [Declare standing roles as one table](build-an-application.md#declare-standing-roles-as-one-table) |

Declare application graph membership with the type-owned
[native schema fragment API](native-schema-fragments.md): entities list aspects
and outgoing relations, fragments list entities and nested fragments (up to 24
members per tuple; nest a tuple or fragment for more), and one
binding set supplies reusable records. One-of case tuples compose with
`JoinCases<Left, Right>` without an SDK case-count cap; nesting and order do not
change the flat group contract. Arrays and nested records become the
existing flat scalar fields. Typed record field handles serve operation bodies,
requirements, principal bindings, bootstrap seeds and authorization predicates without a second field declaration.
A feature fragment may add optional aspects to an entity declared by another
fragment with `Extend<Entity, (Option<Aspect>, Option<Exclusive<Group>>), Relations>`.
The optional third parameter adds outgoing relations and their payload aspects;
positive source minimums are refused, and positive target/pair minimums require a target declared by the extending fragment or one it nests.
Record fields declare `.equality_queryable(true)` individually; scalar binding
sets supply codecs, without a queryability setting. Queryability participates in
derived aspect revisions. Equality resolution refuses an unindexed field even
when its sibling uses the same codec.
Selections remain local to the extending fragment's membership witness and use
the existing field and View APIs. See [shared entity extensions](build-an-application.md#add-optional-aspects-to-a-shared-entity).
Fragment `View::read` preserves typed record refusals and complete field paths for damaged stored rows; the [installed corruption courts](../workspaces/worth-query/crates/worth-query-court-decl-host-native-fragments/tests/worth_query_court_decl_host_native_fragments/native_fragments/stored_value_corruption.rs) cover owned and extension aspects.
Aspect contract revisions derive from portable fields, codec identities, absence and exclusive membership; the [revision courts](../workspaces/worth-query/crates/worth-query-court-decl-host-native-fragments/tests/worth_query_court_decl_host_native_fragments/native_fragments/contract_revisions.rs) cover contract changes and stability under declaration order and Rust marker renames, including relation payloads.
Preimage loci, historical correction-output fields and authored logical keys record unchecked selections; operation association and schema build refuse invalid correction fields with the correction identity and full field path, including codec mismatches. Principal record requirements are also infallible selections; composition refuses missing fields, codec mismatches and invalid write/equality posture with the principal binding name and field path.
Retention demands and correction mechanism expressions are infallible; composition
checks them once and retains the correction identity with the typed demand or mechanism
cause. Pass unfinished query builders to `application_query`; feature composition
preserves the feature owner, query name and original query-definition denial. See
[declaration expressions](native-schema-fragments.md#declaration-expressions-and-composition-refusals).
Installation denials preserve typed field codec failures and their loci through
`field_encoding_denial()`. Conditional `PrimaryGraphPublication` carries the
original primary-graph denial, including its typed Native commit and preparation
causes. See [installation refusals](native-schema-fragments.md).
`fragment::relation_integrity::<R>()` derives descriptive integrity from that relation declaration for operation and query metadata.


Choose [native representations](native-representations.md) before a durable
value binding: flat scalar fields, named entities and actual typed relations.
The [exclusive class aspect contract](native-representations.md#exclusive-class-aspects)
covers tuple-declared cases, atomic sibling clearing and checked presence reads.
Installation carries the exact-one or at-most-one group into Native
`SchemaCompliance`, which checks touched live entities before commit.
Use the whole-case writer for a required group transition.
The [source-subgraph contract and court](source-subgraphs.md) cover partial member
edit, pinned previous state, recorded undo and a generated-member witness.
For allocation-independent, stable persistent identities across rebuilds, splits,
merges, and reorders, declare [persistent naming schemes](build-an-application.md#persistent-naming-schemes)
on the application schema with `decl::application_naming::{ApplicationNameSchemeBuilder, ApplicationGroupNameSchemeBuilder, ApplicationGroupContinuityRule, WorthQueryName}`
and `decl::worth_query_name_discriminator!`. Installed entity, relation, and group
schemes lower into `LoweredExecutionNameSchemeCatalog`, bind into Relational's
schema authority, and mint fixed 32-byte, kind-verified, non-forgeable
`WorthQueryName<K>` handles through `ExecutionNamingCommitAuthority` invariant
across fresh builds, dummy pre-allocations, worker counts, forks, checkpoints,
and tail replay—refusing `MissingBirth`, `DuplicateBirth`, and
`InvalidDiscriminatorBasis` fail-closed with zero committed effects. Installing
a schema installs its declared schemes against the lowered kinds; seed a named
record with `WorthQueryApplicationEntitySeed::persistent_name(role)` (relation
seeds likewise). An installed operation names its own outputs through its
candidate writer: `name_created_entity` / `name_created_relation` declare a
birth from an authored occurrence and role
(`host::application_naming::WorthQueryOutputBirth`, optionally discriminated),
and `retire_*_name`, `split_*_name` and `merge_*_names`
(`WorthQueryOutputMergeKeeper`) declare what its deletions do to held names;
re-minting a retired name in the same operation is `Preserve` continuity
([operation output names](build-an-application.md#operation-output-names)).
The recommended entry is `writer.naming_scope(occurrence)` (`host::primary_graph::NamingScope`):
it binds one `OccurrencePath` (with `sub_scope` / `index` children), takes
typed roles through `birth(role)`, creates and names in one call
(`create_entity`, `link_named`), forwards every posture, and adds
`merge_least_entity` / `merge_least_relation`
(`host::application_naming::WorthQueryLeastMergeKeeper`), which keep the
least parent name whatever order the parents are listed in. Every scheme is
complete (`require_all_births_named` is fixed, not opt-in): a commit leaving
any created record of a schemed kind unnamed refuses `MissingBirth`.
Coupled members name their outputs the same way: every later authored stage
of an edit envelope and every coupled producer an edit runs declares through
its own writer, and Relational's coupled assembly rescopes each member's plan
with its commands and composes them into the envelope's one plan, refusing
the whole envelope typed (`DuplicateBirth`, `MissingBirth`) with zero effects
([coupled stages and producers](build-an-application.md#operation-output-names)).
A later-role output may tell itself apart by an output the same candidate
named earlier in the same occurrence: `same_commit_entity_name` /
`same_commit_relation_name` return a `WorthQuerySameCommitName<K>` that is
only a discriminator value, and the name it stands for is the one the
two-commit route gives.
For a reopened coupled producer, Relational’s `RelationalAuthoredCoupledCandidate::pin_chain`
issues the exact applied image with that producer chain’s writes retracted.
Query decision reads use this pin for fields, walks, aggregates, derived
relations, indexed selection and managed Source and Parent reads. The pin
retains later independent writes and their adjacency revisions. A historical
predecessor read continues to use its publication’s retained input image.
Groups are named at runtime ([#334](https://github.com/recnepspencer/worth/issues/334)):
an operation declares a `WorthQueryGroupPartition<G>` (`G: ApplicationGroupKind`)
through `declare_group_partition` or a naming scope's `declare_groups`, naming
members by `WorthQueryName`, `NameRef` or same-commit name under typed roles and
dissolving held groups; Relational names the changed scope's next partition by
the scheme's continuity rule at commit, refusing typed
(`LineageNameDenial::GroupNaming`) with zero effects, publishes it as one
canonical group lineage frame, and rebuilds group state on fork, history
navigation, checkpoint restore, cold open and replay. Decisions read
`group_name_of::<G, Member>` / `resolve_group::<G, Member>` as tracked facts
(`Exact`/`Plural`/`Retired`/`Ambiguous`), on a committed basis or, in a coupled
producer or later edit-envelope stage, on the unpublished candidate
([#361](https://github.com/recnepspencer/worth/issues/361)): answered from the
commit basis only while the envelope claims no partition of `G`'s scheme
(`CandidateGroupState`), the answer rests on no ended member name or ended,
split or unborn held group (`CandidateNameHistory`), and every member it rests
on stays live (`EndedInCandidate`), each refusal vetoing the envelope with zero
effects; a member that claims `G` after a candidate read of it refuses the
envelope (`PersistentNamingGroupsCandidate.tla`), and
`#[worth_query(group_name)]` projects a row's group names in its read
([group schemes](build-an-application.md#persistent-naming-schemes)).
Declare roles, discriminators and occurrences as Rust types
([naming declared as Rust types](build-an-application.md#naming-declared-as-rust-types)):
`#[derive(WorthQueryNameRole)]` with `#[depends_on(..)]` and numeric
`Instance(u32)` roles, registered by
`ApplicationNameSchemeBuilder::from_roles` / `for_relation_from_roles`;
`#[derive(ApplicationNameDiscriminator)]` over closed values, nested
discriminators and `NameRef<K>` (one declaration for a committed or a
same-commit reference; a committed one may name a retired ancestor or a
cutter the same commit consumes, by its 32-byte identity);
`ApplicationNameSchemeBuilder::structural_identity::<D>()` for names minted
from the discriminator alone, identical whether splits land in one commit
or several, with `D`'s wire bound checked at compile time
(`MAX_STRUCTURAL_DISCRIMINATOR_BYTES`; scaling court
`worth-court-relational-certification` `cost::relational::naming_scaling`,
step and size proofs in `proofs/lean/persistent_naming/`); `OccurrencePath` for composed occurrences with
numeric index order; `WorthQueryOutputBirth::of_role` for a birth under a
typed role (`IndexedRoleDiscriminator` selects an indexed role's split piece
with `NameSelection::keep_side`); and `NamedTarget<K>` for a held name with
its selection.
The persistent-naming protocol is specified in
[`specs/tla/persistent_naming/`](../specs/tla/persistent_naming/PersistentNaming.tla)
and checked with `python3 tools/tla/run_tlc.py check`. The seeded simulation in
`worth-query-court-decl-host-persistent-naming` (`oracle::persistent_naming_dst`;
`WORTH_DST_SEEDS`, `WORTH_DST_TRACE_DIR`) drives real commits against a reference
oracle of that model, including unnamed-birth refusals (`RefuseUnnamedBirth`),
least-keeper merges, two-stage edit envelopes composed into one commit
(`CommitCoupledCreate`, `RefuseCoupledDuplicateBirth`) and candidate-basis
name reads (`PersistentNamingCandidate.tla`, `CandidateEnvelope`), and emits
traces for `run_tlc.py trace`.
Held names survive a Store restart (Phase 7B-1): a Directory Home reopened as
a fresh installation, from a checkpoint plus Journal tail or the Journal
alone, rebuilds the derived name index from persisted births and lineage
events, so every retained `WorthQueryName<K>` (entity, relation and group)
resolves, `resolve_in`s and decodes its `birth_of` exactly as before; a
well-formed identity with no persisted birth refuses `UnknownName` on every
read, and a persisted birth whose parts no longer re-encode to its identity
fails closed. The model's `ReopenFromStore` action and
`StoreReopenEquivalence` invariant cover it, and the durable simulation
(`oracle::persistent_naming_dst::durable`; `WORTH_DST_DURABLE_SEEDS`,
`WORTH_DST_DURABLE_STEPS`) crashes and reopens after every step. Group names
whose lineage a non-head commit published survive a reopen from a checkpoint
too (`#440`, paged `CHK24` naming and group state). Branches never merge named
outputs silently: Query adopts a candidate only onto the head it was forked
from (a diverged adoption refuses typed with zero effects), and Native branch
merge preparation refuses
`MergeExecutionPreparationError::{NamedRecord, NamedLineage, NamedGroupLineage}`
before any effect until producer-rerunning merge exists: adopting or
reconciling a source-named record onto another record, or source named or
group lineage published after the merge base.
A coupled member (a later edit-envelope stage or a coupled producer) reads
names in `decide` exactly as a direct operation does (`name_of`, `resolve`,
`resolve_in`, `relation_name_of`, `resolve_relation`), answered from the
envelope's commit basis and admitted only while the unpublished candidate
leaves every record the answer rests on live at the same identity. A record
an earlier member created and named reads the name and birth the envelope's
commit records (`name_of`, `relation_name_of`, `birth_of`,
`relation_birth_of`), and seals unless a later append (a successor round)
changes that name or birth, which refuses the envelope; one it created unnamed refuses
`UnpublishedCandidateRecord`, a naming plan the commit would refuse refuses
`CandidateNaming`, one it ended refuses `EndedInCandidate`, and a resolution
resting on an ended or unborn name refuses `CandidateNameHistory`, each
vetoing the envelope with zero effects
([candidate-basis reads](build-an-application.md#holding-and-resolving-names)).
Hold names as ordinary values
([names as values, in rows and within an owner](build-an-application.md#names-as-values-in-rows-and-within-an-owner)):
declare a kind once with `decl::application_naming::WorthQueryNamedKind`
(its subject and its `OwnerScope`: `Unowned` or `OwnedThrough` a chain of
`OwnerVia` / `OwnerViaReverse` relation hops); store `WorthQueryName<K>` and
`NamedTarget<K>` as `#[derive(WorthQueryRecord)]` columns and
`#[derive(WorthQueryAction)]` input fields (stock codecs on every
`worth_query_native_scalar_bindings!` set; versioned, kind-tagged stored
text that refuses another kind typed); project a row's own name with
`#[worth_query(name)]` on `#[derive(WorthQueryProjection)]` in the same
read; and resolve within one owner with the decision reader's
`resolve_in(&owner, &held, &selection)`, which refuses `NoCandidateInOwner`
instead of falling back, while unscoped `resolve` reports each `Ambiguous`
candidate with its owners. Never keep a side table of names or a codec for
them.
To hold a name and resolve it later at a reader's pinned basis, use
`host::application_naming::ExecutionNameReader` (`entity_name_of`,
`resolve_entity`, `relation_name_of`, `resolve_relation`; `entity_birth_of` /
`relation_birth_of` read a held name's recorded birth, decoded into its typed
role and discriminator, and `entity_name_for_birth` /
`relation_name_for_birth` look a name up by its birth parts) or the decision
reader's `name_of` / `resolve` / `birth_of` / `name_for_birth` for entities and `relation_name_of` /
`resolve_relation` / `relation_birth_of` / `relation_name_for_birth` for relations, which key every live record the answer
rested on as a decision fact; answers are kind-checked, `Exact` refuses
`Ambiguous { candidates }` rather than picking a member, cost is O(lineage
path), and `NameReadDependencies::currentness_after_commit` reports which
later commits stale a read. Bridge continuity of named records consumes the
same resolution ([holding and resolving names](build-an-application.md#holding-and-resolving-names)).

For a new installed feature, use the
[complete feature definition](build-an-application.md#complete-feature-definitions)
first: `host::worth_query_application_contribution! { pub feature ... }` projects
schema members, action meaning, typed runtime configuration, required roles and
delivery roots. Supply actual handlers and domain configuration through the
generated runtime constructor. An `action_ref` member names an operation and binding
already declared by one correction or ordinary member, with the same action and
runtime projections. Schema composition refuses a missing owner with
`MissingReferencedMutation`; duplicate declarations remain `DuplicateMember`.
Use lower-level builders for specialized composition.
For tracked numerical work, use the
[managed/partitioned computation lifecycle](build-an-application.md#36-declare-and-install-a-partitioned-managed-computation):
declare semantic membership, gather tracked inputs, compute with the original
checkpoint and complete on the owning operation. Canonical identities and
association preserve results across admitted placements; tracked changes refresh
affected partitions while unchanged partitions retain their results.
For application execution, compose
[one process execution service](build-an-application.md#one-process-execution-service):
retain an `Arc<host::runtime::ExecutionAuthority>` above applications and sessions,
pass clones through installation's `with_execution_authority`, and select
`ExecutionRequestPolicy::for_workers` with Serial as the ordinary default.
Choose Automatic placement for independent compute partitions when workload
measurements support it. Propagate typed cancellation, deadline, allocation and
domain failures from the original request.
For submission and recovery, retain the
[original owning action](build-an-application.md#53-execute-through-the-program).

Application installation and reopen require one
`host::application_installation::ApplicationBuildIdentity`, embedded by the
application build pipeline. For zero-boilerplate development builds without a
hand-written `build.rs`, call `decl::worth_query_default_build_id!()` (also
re-exported in `host::program_transition`) or
`WorthQueryApplicationHomeBuildIdentity::package_default(override_env, descriptor)`:
it honors an explicit `WORTH_IMPLEMENTATION_BUILD_ID` env override (failing
closed if malformed or zero) and otherwise derives a deterministic nonzero UUID
from `concat!(env!("CARGO_PKG_NAME"), "@", env!("CARGO_PKG_VERSION"))`. Query
binds it to every producer, including `INPUT_REUSE=None`. Repeated launches of
one artifact retain its embedded identity; a new build causes derived output to
regenerate while preserving authored source and references.
See [build identity](build-an-application.md#application-build-identity) and
[in-place program upgrades](application-home.md#in-place-program-upgrades-v2---v3--zero-boilerplate-build-identity).


External-input capture and original mutation description are distinct custody.
For resumable provider-revision admission, use
`WorthQueryCapturedExternalInput::admit_preserving(&provider)` and retain its
returned `(original_capture, provider_denial)` on refusal. Retry that original
capture with the provider. The one-shot `admit` discards capture on refusal.
Pass the admitted capture into the authorized action. See
[external input on an action](build-an-application.md#32-attach-actions-to-features).

Signing provenance and supersession parts use the descriptive
`application_schema::CanonicalDigestId`, available through `worth-query-decl`.
Construct it from the actual 32 digest bytes; binary codecs emit a fixed byte
string and human-readable codecs emit 64 hexadecimal digits. Retired digest
integer arrays refuse decoding. The value grants no signing or runtime authority.

Program validation admits finite canonicalization work through
`ApplicationProgramDefinition::CANONICAL_REVISION_BUDGET` and the program facade's
`CanonicalDigestWorkBudget`. The default covers 4096 entries and 1 MiB; override
the declaration's finite ceiling for a larger program. Handle a validation
refusal before installation. See
[program validation](build-an-application.md#35-validate).

Installed graph-obligation, query and authorization identity budgets derive from the
admitted declaration: 16 times its canonical entries and bytes. Package validation
owns the shared 64 MiB declaration ceiling and byte-derived entry bound, with
typed requested/maximum refusal counts. An installed aftermath identity shares
that ceiling, so a recorded inverse's demand has no smaller fixed width.
Distinct contracts count once; complete
field masks count once per projection. Exact references, partial masks, paths
and bindings remain committed. See
[installation limits](build-an-application.md#4-install-or-reopen).
Query, operation, resource and schema-binding installation denials expose
`canonical_denial()` for the original canonical cause and requested/maximum
counts when canonical derivation refuses.

For mutations, prepare the typed decision through `DecisionReader`, then consume
its values and native targets through `CandidateWriter`. Propagate preparation
or publication denials; a successful commit publishes the validated candidate
atomically. An existing-field write without its exact decision observation
returns typed `UnobservedWrite`; its `unobserved_write()` cause identifies the
full entity occurrence and installed field locator without field contents.
Early writer refusals remain handler failures; defensive commit lowering
retains `EffectLowering` instead of a generic proposal-binding rejection.
See [prepared decisions and typed effects](build-an-application.md#prepared-decisions-and-typed-effects).

Committed-storage read failures retain `StorageUnavailable` with their subject
and cause through Query's execution denials. The Host `primary_graph` facade
exports `RelationalStorageUnavailable`, `RelationalStorageSubject`, and
`RelationalStorageUnavailableCause`. Preserve that refusal when handling a
provider-session failure; an unavailable record is not an absent record.
For managed Source refusals, the same facade names
`ManagedIndexSourcePreparationDenial`, `DerivedRelationReadDenial`,
and `StructuralReadError`. Applications
can preserve original request and Native causes without importing an internal crate.
The same facade exposes `CurrentProductReadDependencyDenial` and
`RelationalPublicationReadDependencyDenial` for current-read publication refusals.

A refused Query commit exposes its original structured fields through
`WorthQueryApplicationCommitDenial::invariant_violation_fields()`. An
`EntityAspectExclusion` carries the record, kind, group, requirement and active
count. `PartitionIsolation` carries both partition IDs, both endpoint references,
the relation kind, and the relation ID when issued; it is also available through
`relation_law()`.

Native platform owners read exact snapshot kind/aspect and retirement metadata
through request-aware `read_*` operations. Post-publication optional proof
sealing uses `pin_resident_entity_metadata`: it requires already accepted Head
custody and this runtime's aspect-name meanings, performs no source read, and
returns a typed cold-pin refusal. `RelationalPinnedEntityMetadata` exposes current
kind, aspect revision and retirement only; historical reads require Full custody.

Native exact read capabilities retain the selected root and an isolated persistent
dictionary; creating a pin performs no region or symbol-page I/O. Each read
admits its reached regions under the original request. `RelationalPinnedRead::symbols()`
returns an owned persistent snapshot of the meanings admitted so far. For a cold
symbol, use `with_symbol_text(request, symbol, inspect)` to borrow its native
text after admitting only the required page; preserve typed storage refusals.
Use `observe_string_field_borrowed(value, request, inspect)` for logical
field text in any storage form. Inline text borrows the input and symbol text
borrows the exact pin's admitted dictionary page.

A complete `PinnedStructuralWalk` exposes a canonical commitment and
`remains_equal_on_pin(other, request)` to repeat its canonical scope and
compare the complete facts under the original request. For installed
EntityField indexes, `IndexAuthority::ensure_selected_entity_field_indexes_for_basis`
deduplicates selections and refreshes stale generations from authentic native
predecessors under the supplied maintenance budget.

Native `WorkerIntentBatch` and `MutationIntent` expose
`estimated_retained_bytes()` for retained-memory admission. The estimates
include inline storage, spare capacity and reachable immutable backing.

A commit's dictionary work is `O(|touched|)` persistent writes that share every
existing text: reserving and publishing a record's client key copies no other
key's text and materializes no dictionary (scaling court
`worth-court-relational-certification` `cost::relational::symbol_scaling`; step
bound and full-snapshot equivalence proofs in `proofs/lean/relational_symbol_commit/`).
`inspect_snapshot(request, handle)` reads live counts from that exact root's
carried region facts without materializing record regions. Checkpoint restore
checks the facts against the selected root commitment, and member admission
independently checks them against actual record data.
Native checkpoints are `CHK24` with `REG8` region members. Obsolete frames refuse
with typed `RecoveryFailureClass::UnsupportedCheckpointVersion { found, supported }`
(region members: `UnsupportedRegionImageVersion`). Reopen retains only the
fixed-size roots of the paged record-identity tables; a partition's allocator rows
fault through the working set on its first allocation, and an unreadable page
refuses that allocation with `RecordAllocationDenial::IdentityPageUnavailable`.
Each region leaf records a `REG8` chunk placement; a cold-backed cell bound to
the working set serves summary-pruned head-kind and outgoing-adjacency scans
from it via `RelationalRegionResidency::recorded_chunks()` without materializing
the region.
Exact kind projections and packetized kind queries route through the selected
root's maintained kind directory. They admit only reached Head regions and
materialize matching typed generations; empty kinds require no record I/O.
Retained exact roots keep their own directory across later edits and slot reuse.

Native retained-version reads use `read_truth().try_read_version(request, version)`.
The existing owner funds Full materialization from that request; an unavailable
retained basis returns `HistoricalVisibilityDenial` rather than inferred absence.
Exact owner-issued observations remain readable through `read_observation`.

Native branch lifecycle is durable end to end. `fork_port().admit_retained_fork_source(&basis)`
plus `fork_retained_branch` forks from an exact historical root with or without a
medium; recovery rebuilds that root (from the replayed tail or the checkpoint image a
retained component recorded) and replays the fork without copying base chunks.
`archive_branch` keeps the root readable and refuses writes (`Archived`); `delete_branch`
retires the name permanently (`RetiredTarget` on recreate, across crashes). Candidates
prepared concurrently on independent branches publish in FIFO reservation order and both
survive reopen, whatever order their record slots were reserved in.

Use `RuntimeWorldOwner::history_custody_port()` to issue
a weak port for exact publication protection. The returned guard retains that
publication against history reclamation until it drops.

Whole-Home frontier pins: a Home's `frontier_retention()` (Store Application; public on
Directory `WorldReadmittedApplicationHome` and `ReadmittedApplicationHome` in release
builds, returning `DurableHomeRetention`) implements
World's `RuntimeWorldRetentionPort`: `capture_and_pin_frontier(PinSpec)` returns a
`PinnedFrontierLease` holding a sealed `HomeRootManifest`; `expire_lease`,
`lease_state`, `pinned_manifest` and `settle_drained` drive `Active -> Expiring -> Expired`
with `NestedDropPolicy`. `into_catalog_pin` keeps a pin for a durable catalog entry. Memory
Homes use `VolatileHomeRetention` with the same verified state machine. Store-level owners
use `ServingPhysicalRuntime::root_pins()` (`physical_runtime::stability::durable_pins`) directly.

Native platform diagnostics inspect publication-medium ownership through
`runtime.durability().has_bound_durable_medium()`. A fork can return false while
retaining its original cold readers and transition history. This immutable
observation leaves operation admission with the owning ports.

Native checkpoint owners inspect a capture through
`RelationalNativeCheckpoint::acknowledgement_progress()` and
`facade::durability::RelationalCheckpointAcknowledgementProgress`. The immutable
observation distinguishes pending DATA placement, source retirement and completion;
an active driver returns typed `Busy`, and decoded unbound bytes have no progress.
Progress describes that original capture; selection validity remains with its owner.

Native index DATA inspection uses the projection's request-aware
`bounded_index_relations_for_frontier`. It includes audit-retained edges under
the same visibility rule as index maintenance; ordinary frontier queries retain
their Live-only rule. The result preserves typed storage and work-bound refusals.

Native conditional observation owners borrow the genuine computed effect through
`BridgeConditionalCausalObservation::computed_evaluation()` and its observed
before/after Signal versions. The original Signal verdict, suppression reason
and comparison survive; passive decisions have no computed report. Scheduling
and readiness evidence describes those installed contracts and supplies no
application output-equivalence association. See [read-only Native observation custody](../crates/worth-runtime-bridge/README.md#read-only-native-observation-custody).
`compare_exact_output` supplies a fixed baseline/candidate computation in a fresh
private Signal partition; its paired observations do not independently establish
Native field provenance or application permission.
Installed Query platform owners can report an existing Native observation
through `WorthQueryInstalledApplicationBridge::assemble_native_causal_report`.
It uses the actual sealed Memory owner and preserves source refusal separately
from envelope-construction refusal in `WorthQueryBridgeCausalReportingDenial`.
Reporting retains the original observation; fresh application inspection still
requires its independently admitted Query request. Authored Home owners retain
their typed unsupported-route refusal for this reporting operation.

Producer bindings can declare the bounded field scope with
`output_equivalence()` returning
`WorthQueryProducerOutputEquivalence::exact_u64(Field::reference())`.
The required standard u64 field belongs to the binding's exactly-one Preserve
role. Declaration and installed Native/value contracts seal its meaning into the
producer edition. Keep the original settled-output query observation and authored
source receipt, then use a fresh independently admitted `evaluated_by` request to
inspect the owner-issued Changed or Equivalent decision for that bounded role.
See [performed producer output evaluation](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#performed-producer-output-evaluation).

Native generation payload inspection uses request-aware `read_latest_generation`,
`read_published_generation_for_commit`, `read_published_generation_for_observation`
and `read_generations_for_version`; a deferred index image is never reported as
an absent generation. The no-load `generation_residency_for_observation` observer
returns `DerivedIndexGenerationResidency::{DeferredImage, Absent, Published}`.
That cache status carries no payload or read authority and does not warm an image.

Applied Native aspect payloads retain their original-request reservation in the
actual entity/relation extra shared by current rows, historical metadata and
private mutation views. Replacement admits its own output; snapshot holders keep
their original owners. Successful field lowering and readmission also retain
the original request's bill with the actual private patch until consumption;
checked clone bounds exclude source spare capacity. Request-driven historical
metadata production also reserves each existing metadata allocation before
history edits; snapshots and moved values retain that fixed bill. Controlled
column/map nodes, fixed pages and scalar-directory writes independently retain
their actual backing bills; inline scalars add no fictitious value allocation.
Partial construction keeps admitted nodes until workspace destruction, while
escaped payloads keep only their own bills. Ordinary image/maintenance copies,
legacy adjacency/bitset backing, revision-map and independently constructed
Digest/default payloads remain open. Existing diagnostic/error allocation and
remaining replay/canonical-copy paths remain separate. These are specific backing
contracts with localized footprint costs, not whole replay or Complete funding.
See [applied aspect custody](../crates/worth-relational/README.md#retain-applied-aspect-payloads)
and [controlled node backing](../crates/worth-relational/README.md#retain-controlled-node-and-page-backing).

Native storage statistics, partition statistics, chunk summaries and chunk
diagnostics take the caller's execution request and return a fallible result.
They explicitly demand the whole mirror and retain that resident edition for
the computation; a cold-storage refusal must remain a typed read failure.

Platform owners can borrow the existing targets of a validated native mutation
with `ValidatedMutationFootprint::records()`. Iterate its borrowed records to
inspect each target, preserving multiplicity and the footprint's field and scope
checks.

Platform runtime owners use native partitions with `run_retained_run` or
`run_reduce_retained_native` to retain values accepted by canonical settlement.
Retain the returned owner for as long as its immutable values are needed. Reuse
checks a fresh request's controls; the caller qualifies input equality and
currentness. `accounted_cost()` is optional: `None` means cost was not measured.
For explicit payload and cost contracts, use lower-level methods
including `run_retained`, `run_retained_inputs` and
`run_reduce_retained_holding`.
Their genuine receipts carry original checkpoint prefixes; a value that lacks
the required cost qualification must execute again. See
[retained native results](../crates/worth-execution/README.md#retained-native-results).

Platform byte producers use `ExecutionRequestArrayBuilder<u8>::seal_immutable_bytes`
to retain immutable output with both payload and actual shared control storage
admitted through the original request. The byte owner keeps those admissions
through its final clone; its payload charge remains separately observable.
`ExecutionImmutableBytes::is_external_backing()` distinguishes external custody
from allocated fixed backing; it proves no admission or execution permission. See
[execution backing admission](../crates/worth-execution/README.md).

Platform native ordered-map owners move non-`Clone` payloads through
`ExecutionOrderedMapCell::prepare_owned_native_for_request`, then consume the
actual detached cell with `insert_owned_vacant_prepared` on their unique map.
`remove_owned_retaining_unique` preserves the actual retired allocation for
payload disposal outside the owner gate. Payload heap admission remains with
its concrete owner. See [execution backing admission](../crates/worth-execution/README.md).
Platform owners of exact contiguous request storage use
`ExecutionRequestArrayBuilder::allocate(original_request, count)`. Push initializes
its prefix; `replace_initialized(index, value)` moves within that prefix without
new allocation or custody. Both consult the original request. Seal consumes the
builder into the same immutable `ExecutionArray`; a stopped request cannot seal.
See [fixed payload custody](../crates/worth-execution/README.md).

Platform pre-effect entries use `ExecutionRequest::prepare_native` to prepare
dependent values under one supplied request: standalone entry establishes its
existing SDK scope once, while active same-lineage carriage reuses the actual
meter and its remaining allowance. Propagate both typed execution and domain
failures before publication. This port does not retain an already performed
effect through interruption. See
[Execution request entry](../crates/worth-execution/README.md).

Platform effectful owners use `ExecutionRequest::run_native_completion` to keep
their original business result and custody through subsequent maintenance on
the same native scope. Returned callback values survive final or nested stops;
pre-callback admission and interruption still refuse. This retains actual parent
accounting and latched stops without granting new allowance or imposing
accounting on worker-only requests. The physical report observes execution;
returning custody does not prove commitment. Accounted effectful owners use
`ExecutionRequest::run_completion(ceiling, operation)` for the same guarded
custody contract and the existing aggregate `ExecutionReport`. It reuses one
accounted scope, projects the actual descendant before admission, and retains
the original declared ceiling and remaining allowance. Neither completion port
invokes an effectful callback through an existing own or untaken joined stop.
See [Execution request entry](../crates/worth-execution/README.md).

Effectful installed application calls use
`with_funded_application_completion(scope, allocation, callback)`. It retains
that callback's exact returned outcome through late settlement on the same
request, controls and caller funding; pre-entry stops still refuse. Edit-envelope
`execute_performed` selects this custody. Ordinary advancement and
`resolve_idempotency` keep their existing settlement behavior. A returned refusal
or cleanup owner is not a commit certificate or permission for further effects.

Platform-owned ordered retained metadata uses `ExecutionOrderedMap<K, V>`:
shared-root cloning and canonical iteration preserve original custody.
Retain the returned root while reading or applying later edits. `accounted_bytes()`
returns the available byte measurement; handle `None` as unmeasured.
`rank_of`/`entry_at` use actual structural counts rather than prefix scans.
Private maps with `Copy` keys and values can prepare an
`ExecutionOrderedMapCell` with the original request, then use unique insertion,
replacement and retaining removal without allocating map backing. Actual touched
owners must be unique; alias refusal preserves the input. Removed cells retain
their original owners and grants for disposal outside caller locks. Ordinary
`prepare_in` remains explicit and creates no request.
Deliberately accounted reduction shape-cost inspection accepts removals/insertions through
`checked_full_build_cost_after_edits`, reusing native edit traversal without
combining values.
See [funded ordered storage](../crates/worth-execution/README.md#funded-ordered-storage).

For a platform owner's keyless map, `run_retained_run` issues an opaque
`ExecutionRetainedRun` after real native completion. `prior.advance_native`
accepts changed values and canonical removed identities only; native settlement
keeps qualified unchanged ranges. Qualify unchanged inputs before calling advance;
propagate stopped-prefix or missing-qualification refusals. Accounted reuse follows
the original receipt at its work boundary. See
[persistent native runs](../crates/worth-execution/README.md#persistent-native-runs).

Platform scalar owners carry complete canonical atomic domain values using
`ScalarAspectType::InlineBytes` and the immutable `InlineBytes` carrier. This
serves pure observations that receive the whole scalar without Native resolver
authority. The actual generic certification consumers are InlineCounterBinding
(the conditional counter), RatioBinding and the deliberately broken binary
write-admission binding; see the [complete consumer and route inventory](inline-atomic-content-boundary.md).
Native content owns ordered numerical data and splines at every size through
ContentRef, including admission, integrity, retention and reconstruction.
References occupy format-bound fields of a flat Struct aspect; there is no
whole-aspect content shape or standalone content-contract builder. Size
never chooses between these meanings; frames above 16 MiB refuse at admission
before effects. Inline bytes are not an alternative dataset or blob path.
Its native framing ceiling is
4,294,967,290 payload bytes; oversized lengths return `InlineBytesLengthDenial`
before admission. The carrier supplies no domain comparison or index hooks.
See [inline opaque values](build-an-application.md#inline-opaque-values).

Applications adopt a complete canonical atomic value through the existing
value-binding macro's `binary: OwnerDelegate` arm. Its Query-free pure owner
keeps normalization, canonical bytes, admission and terminal rendering; the entry
delegate supplies finite bounds, identity, unit and frame. Binary and explicitly
marked canonical domain atoms require the same per-binding source guard and have
distinct portable protocols from established structured canonical artifacts.
Ordinary domain field writes must pass the installed owner's admitted
reader and canonical byte comparison under the original request before provider
lowering or publication; an unreadable encoding returns a typed commit refusal.
See the [compiled entry delegate](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/topology_entry/src/domain_values/binding.rs)
and [representation and guard guidance](build-an-application.md#inline-opaque-values).

For independently edited persisted structure, use the
[native representation table](native-representations.md). For an intentional identity-free, reference-free canonical atom or
an explicit document boundary, use
`decl::worth_query_value_binding!`'s `scalar: String, canonical,` arm with
`decl::application_schema::WorthValue` derivation (or the pure owner's existing
value). Record the owner, representation policy, reason and reference guard.
The entire atom is one native field: its nested grammar grants no inner-field
read, patch, touch or invalidation. See the
[Store grain contract](../plans/worth-store/storage-foundation-aspect-native-gate.md#current-value-grain-contract).
The installed value-binding catalog retains the derived
shape and any explicit domain representation policy. Fixed arrays, checked
indices, `Box`, exact
pairs and tagged named variants use the checked seed path. Complete closure
admission checks every child, including unselected variants. Keep these pure
descriptions in the schema owner. Projection reads use the installed codec and
original request controls. Propagate decoder refusals: an ignored failure vetoes
completion.
Opaque owners supply admitted seeds.
Use an explicit field `worth_value(delegate = ...)` for a real domain-owned
constructor. For sealed original-text documents, `native_envelope: Envelope`
delegates the pure owner's `CanonicalDocumentCodec` readers and exact failures.
For derived readiness, use `WorthQueryOutputReadinessContractBuilder::for_field`
and typed `field_dependency` entries, then `build_typed`. The generated contract
is sealed against the actual installed field and complete aspect catalogs before
configuration. Its `delivery_ordinal` distinguishes delivery selection from
eligibility and uses the actual canonical node order. See
[canonical values and derived readiness](build-an-application.md#canonical-nested-values-and-derived-readiness).
Continuation and live delivery retain decode custody through their native final
handoff. For cumulative reads of a retained invariant snapshot, use
`snapshot.read_fields(&execution, |read| ...)`; its scoped `read.field(...)`
calls borrow the original pin and refuse the entire output after an ignored
decode failure or late cancellation.
The installed `value_meaning()` roster checks executable and native field
contracts; native canonical codec digests carry the same emitted meaning.
Use the retained catalogue's `same_installation_as(&other)` to compare its actual
immutable backing. Clones match; independent installation or restore does not,
even with equal field meaning. This grants no request, snapshot or settlement authority.
Producer readiness uses the actual output-role carrier and its emitted meaning.
Predecessor comparison requires explicit semantic aspect revision advancement
for changed meaning and grants no recovered-transition permission.
Native codec-retirement transition (`restore_native_checkpoint_for_codec_transition_with_authority`
and `begin_recovered_codec_transition`) supports whole-output derived-codec
retirement when authenticated native Create/Preserve publication succession
still covers every present field. Wiring whole-output derived-codec retirement
into Directory Home's `with_program_transition` Host route remains deferred.
Complete membership is independent of individual data writes: unchanged
companions and genuinely executed no-data Preserve retain their original
identities, while no-contact reuse retains its performed provenance. Dynamic
families may allocate and retire members through actual native operations;
each member retains its own birth and exact predecessor write positions.
An intervening ordinary write, including equal bytes, revokes continuity.
Only a genuine complete native codec retirement can close that generation for
fresh target creation; ordinary deletion or producer Retire cannot free it.
It preserves authored bytes and identities on
the same carrier and requires the installed target producer to rebuild output.
A closed set of native producer-owned internal relations can retire with its
output records when both endpoints are independently proven in that same
publication. Related ordering can survive when its key codec stays unchanged.
A producer owns every relation it actually allocates/creates touching at least
one output, including new boundary edges during Preserve; external endpoints
remain external entities. Before/candidate/cold association authenticates the
complete relation roster and its birth/write succession. Independently committed
crossing references may survive in either direction without being adopted; exact
native creation/allocation distinguishes them from omitted producer ownership.
Internal and claimed-owned relations require complete native provenance.
Destructive retirement remains closed: external or rewritten relations, protected
or partly classified fields, affected invariants, changed ordering keys and join
consequences refuse before publication; ordinary restore remains exact. Surviving application relations
are selected with the same bounded native reads as entities and rejudged through
`RelationMutationIntent::Revalidate(RevalidateRelationIntent { relation_id })`.
This native read demand schedules installed rules against the actual preimage;
it changes no endpoint, field, record version or lineage and claims no write or
rollback restoration. Rules that overlap retired relations remain refused. Independently produced
surviving output requires complete native original association and exact present
identity/kind/payload plus compatible installed roles. It retains historical
correspondence without readiness facts, through normal capture and the same
funded deferred/acknowledged repair capsule. Every disposition first validates complete original native publication membership,
including present optional outputs. Mixed or incomplete outputs refuse;
only real installed producer publication can establish target currentness.
An existing continuation resumes
through its original runtime and retained index generation, while a new target
request reads only genuinely regenerated target output. See the
[historical query lifecycle](build-an-application.md#protected-continuation-pages).
See [canonical nested values and derived readiness](build-an-application.md#canonical-nested-values-and-derived-readiness)
for supported grammar, native checkpoint examples and the current package
archive refusal. Representation limits do not grant request resources,
currentness or codec-transition permission.

For managed and partitioned computation, declare domain values and use the
installed owner's `decision_plan` to prepare, compute and complete them under
the original request. See
[managed computation](build-an-application.md#36-declare-and-install-a-partitioned-managed-computation).

`WorthQueryInvariantEntityIdentity` has its own native resident contract for the
shared entity-key allocation. Clones preserve that backing and its original
reader authority; resident description grants no read, currentness or mutation
authority and introduces no process-wide deduplication promise.

Platform storage owners use `ExecutionAllocationPolicy::reserve_memory(bytes)`
before copying when their contract requires admission. Accounted leases return
a reservation to retain with that payload. A worker-only lease checks request
status and returns `None`; the allocation owner still handles layout and allocator
failures. Retain an accounted reservation until the payload is released. See
[Execution payload custody](../crates/worth-execution/README.md)
for the ownership and refusal contract; this grants no graph or publication authority.

Choose a task and follow its guide for the exact calls and result handling.

| I want to… | Use (facade path / call) | Guide |
|---|---|---|
| Declare and install a component set | Build `ApplicationComponentSetDefinition::new(set_ref).coupled_by(relation_ref)` and add it with `schema.components(definition)`. Different coupling markers share one declared member type; completed schemas and portable readmission normalize the roster and validate its actual homogeneous relations. Results use genuine Native persistent identities. Choose privileged inspection, scoped operation, ordinary invariant or declared Query reads below. | [Component declarations](../workspaces/worth-query/docs/modeling/relation-laws.md#component-set-declarations), [public topology example](../workspaces/worth-query/docs/modeling/relation-laws.md#public-topology-island-consumer) |
| Read the persistent identity of an automatic orbit or component | Install an entity naming scheme for the aggregate's carrier kind, then read membership or lineage from a committed pin | Native aggregate declarations and pinned reads | Publication names the touched partition through the canonical group delta authority. Two cases of one carrier use distinct keys made from the carrier name, projected domain and case. The automatic scheme uses the aggregate definition identity and anchor continuity. Custom-invariant aggregate readers return `SourceUnavailable` for named contracts without aborting validation. Applied-candidate aggregate pins return `PublicationRequired`. Unnamed carrier kinds retain Native aggregate identity and lineage. |
| Declare finite projected member meaning | Use `ApplicationProjectedMemberDomainRef`, `ApplicationProjectedMemberCaseRef` and `ApplicationProjectedMemberDomainDefinition`, then `schema.projected_member_domain(definition)`. This declares portable carrier/case meaning with fresh carrier closure; it creates no stored entity or live member. Genuine views bind observations to the actual registered Native domain and selected carrier generation. | [Projected member domain meaning](../workspaces/worth-query/crates/worth-query-decl/README.md#projected-member-domain-meaning) |
| Define components over carrier/case members | Use `ApplicationComponentSetRef::projected` and `schema.derived_components(ApplicationDerivedComponentSetDefinition::new(set, source))` with a homogeneous declared derived source. Case-restricted carrier lifts, composition, union and intersection express adjacency; self-edge exclusion compares complete logical keys. Domain context must come from actual source incidences. | [Finite projected sources and composition](../workspaces/worth-query/docs/domain-capabilities/canonical-graph-obligation-progression.md#finite-projected-sources-and-composition) |
| Read components and enforce counts in an ordinary invariant | Resolve `typed_component_set(set_ref)` in the invariant factory, declaring its member entity and every physical source relation in both read closure and applicability. Proposed/committed views expose `component_of(&binding, &member)`, `components(&binding)` and `component_count(&binding)` with real Native identities/members. Preparation admits actual members/edges; evaluation cannot widen that footprint. Empty counts still schedule after real member creation/deletion. Complete census work may grow with the exact-view inventory; Of selects only its cohort. | [Ordinary invariant component reads](../workspaces/worth-query/docs/modeling/relation-laws.md#ordinary-invariant-component-reads) |
| Declare an operation’s component visibility paths | `schema.operation_component_read(ApplicationOperationComponentReadDefinition::new(operation_ref, set_ref, path).also_path(other_path))` binds a canonical typed path union to the actual mutation root and installed set. The set requires `OperationReads<Operation>`. Portable descriptions undergo fresh schema closure and installed-spine checks; admitted readers consume only the actual installed scope and their original root, never an atomic relation grant. | [Operation component scopes](../workspaces/worth-query/docs/modeling/relation-laws.md#operation-component-scope-declarations) |
| Inspect a complete persistent component under installation authority | The installation-owned invariant projection reader exposes `component_of(set_ref, &member)` with `identity()`, `members()` and `len()`, and `component_lineage(set_ref, &identity)`. It selects the installed Native definition, admits every member and reads every coupling source in both directions at the same snapshot. This privileged inspection records no publication decision dependencies; ordinary scoped publication reads use the separate admitted-operation entrance below. | [Component inspection](../workspaces/worth-query/docs/modeling/relation-laws.md#privileged-component-inspection) |
| Read a signed total and source count over exclusive incoming relations | Use the projection reader’s `summarize_exclusive_incoming(relation, field, target)`. Relational maintains the installed aggregate on every writer’s commit and selects its generation on the exact branch snapshot. Applied overlays and Homes opened from a pre-R4-B catalog use a bounded native projection. The next Home program transition installs the aggregate definitions. Multiple outgoing edges of the selected kind, missing signed values, and totals outside `i64` yield typed read refusals. | [Query aggregate read](../workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/invariant_projection/aggregate.rs) |
| Read a bounded canonical touch window | Borrow `runtime.publication().commit_touches()`, take `latest_position()`, and use `touched_commits_after(&execution, window)` to select authoring branches and exact relation endpoint pairs. The next cursor includes examined irrelevant commits. A refusal keeps the original cursor available for retry. | [Relational touch window](../crates/worth-relational-publication/src/publication/touch_window.rs) |
| Inspect a logical component under installation authority | `entity_member(&entity)`, `derived_member_relations_from(relation, &member)` and `graph_component_of(set, relation, &member)` consume the exact installed Native domain/source at the selected stored snapshot. Results retain complete membership, genuine aggregate identity and original source/allocation custody. Members cannot cross projection authorities or snapshots, become entity mutation targets, or supply tracked operation facts. `component_lineage(set, identity)` reads actual stored lineage without requiring a live member. | [Privileged logical component inspection](../workspaces/worth-query/docs/modeling/relation-laws.md#privileged-logical-component-inspection) |
| Read and track complete components in an admitted operation | Operation projection and handler decision readers expose `component_of(set_ref, &member)`, `components(set_ref)` and `component_count(set_ref)`. Every returned Native cohort must be wholly visible through installed paths to the exact admitted root. Enumeration/count use the complete forward universe and retain negative/empty evidence; swallowed failures prevent sealing. Source revisions and original Native bodies govern reuse. | [Scoped component reads](../workspaces/worth-query/docs/modeling/relation-laws.md#scoped-component-decision-reads) |
| Declare a complete component query result | `ApplicationQueryComponentRef::of_scope_member` or `::census`, `.component_selection(ref)` and an explicit `.root_path(...)` union preserve one typed metadata slot for identity, membership and count. `.components_by(...)` governs the whole slot. Complete-schema and portable readmission validate its set, member and visibility paths. Installation and archives retain this meaning. One-shot results expose `.components(ref)`, `.len()`, `.iter()`, and each Native identity/member group. Of proves each complete cohort visible to the exact scope root; Census retains the complete forward universe, including empty/negative evidence. Closed slots refuse before Native acquisition, partial cohorts and result-limit truncation refuse, and original source bodies govern reuse. | [Declared component-query contracts](../workspaces/worth-query/docs/modeling/relation-laws.md#declared-component-query-contracts) |
| Declare a concrete operation's access once | `decl::worth_query_operation!(... input Input; access { ... })` generates Rust capabilities and the schema projection; `schema.declared_operation::<Operation>(definition)` installs it with explicit effect/aftermath policy. Declare the complete read/effect/precondition set. Compile-time capabilities may follow inline: `input Input; access { ... }; reads [Inbox]; creates [Task]; links [InboxTasks];` expands to the standalone `worth_query_operation_reads!` family, which remains available. | [Operation access](build-an-application.md#21-declare-operation-access-once) |
| Share one access list across several operations | `decl::worth_query_access_fragment! { stock_posting_access { read_entities: [..]; read_fields: [..]; writes: [..]; creates: [..]; links: [..]; } }`, re-exported with `pub(crate) use stock_posting_access;`, then `include: [super::posting::stock_posting_access, ..];` in `worth_query_operation!`'s `access { .. }` or `#[derive(WorthQueryAction)]`'s `access(include: [..]; ..)`. A fragment accepts every access kind and may itself `include` other fragments. Paths inside a fragment resolve where it is included, so write them `crate::`-qualified. One operation's access is a set: field reads, writes and expectations repeated across fragments and inline clauses register once; entity, relation and effect members implement per-operation capability traits, so each is named once per operation (a repeat is a conflicting-impl compile error). Generates the same capabilities and schema projection as inline clauses; no runtime registry | [Reusable access fragments](build-an-application.md#reuse-access-with-fragments), [court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/access_fragment_dx/mod.rs) |
| Share exact decision-read contents between operations | Author `ApplicationDecisionReadScopeDefinition<Schema, Scope>` once with typed entity/field/relation/derived or managed-Parent targets, register it with `decision_read_scope`, then resolve `decision_read_scope_reference::<Scope>()` and call `operation_decision_read_scope(operation, reference)`. `Scope: OperationReads<Operation>` is required. Inline grants union with shared contents; names grant nothing. Identity binds contents and ignores insertion order and Rust marker names. Installed leaves and portable references avoid repeated durable grant payloads. Schema identity rule v19 and typed package manifest v2 carry the new closed record forms. | [Scope authoring and compile boundary](../workspaces/worth-query/crates/worth-query-declaration/src/application_schema/decision_read_authoring/reference.rs), [real Host reader example](../workspaces/worth-query/crates/worth-query-court-decl-host/tests/worth_query_court_decl_host/content_door/shared_reads.rs) |
| Export the package actually installed by Host | Call `application.runtime().export_domain_package(owner, host::domain::WorthQueryPortablePackageExportLimits::DEFAULT)`. The installed index exports its retained admitted package, including composed contributions. Unknown owners and export limits return typed `WorthQueryInstalledPackageExportDenial`. Feed its typed records to the existing SDK reconstruction API, then validate freshly against the independently retained installed package identity. Exported descriptions grant no runtime authority. | [Installed export owner](../workspaces/worth-query/crates/worth-query-installation/src/installed_index/export.rs), [production Host roundtrip](../workspaces/worth-query/crates/worth-query-court-decl-host/tests/worth_query_court_decl_host/producer_succession/installed_export.rs) |
| Select an installed managed index during setup | Use `runtime.installed_schema().installed_managed_index::<Index>()`; it resolves the indexed catalog entry with exact schema/recipe/Source correspondence. Absence returns `InvalidManagedIndexDefinition`; incompatible meaning returns `ManagedIndexBindingMeaningChanged`. Reissue retains the actual compiled leaf; `is_installed_in` and `admits_parent` reject another installation, even with the same Rust schema and identical descriptions. Provider setup already uses this accessor. In the production bootstrap closure, call `graph.initialize_managed_index::<Index>(phase)` before seeding: the receiving provider must match the actual `(Schema, Index)` binding. Lookup grants no READ or construction permission; initialization belongs only to one fresh unpublished seed attempt and is unavailable on a live runtime. | [Typed accessor](../workspaces/worth-query/crates/worth-query-installation/src/application_query/managed_index/installed.rs), [compiled public bootstrap example and boundary](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/managed_index/refusing/host.rs) |
| Install a large initial population | In the bootstrap closure, bind seeds and call `graph.commit_seed_batch(phase)` per bounded batch. Each batch is one canonical commit whose artifact encodes only that batch's rows; a frame over 256 MiB refuses `RelationalCommitRejected` naming `CanonicalArtifactEncoding(SizeLimit)` with nothing installed. A relation seed joins endpoints seeded in its own batch. | [Seed batches](../workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/bootstrap/seed_batches.rs), [10,000-island batched installation](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/topology_entry/src/checkpoint_recovery/component_islands/world/seed.rs) |
| Complete an effectful business Back or global ending | Retain the original guarded owner; after real external completion, call `completed.accept_local_action(&fresh_request, workflow)`. The original binding's native admission—required abilities/policies or its exact installed capability, never Advance—admits exact route/custody settlement. Inspect returned progress and retain cleanup; exact replay never repeats business effects. Suppressed effects confirm their original joint settlement. | [Local action completion](../workspaces/worth-query/docs/foundations/workflows.md#complete-a-local-action-with-an-external-effect) |
| Attach a fresh record to the admitted creator | `creation.link_to_principal::<Binding, Relation>(relation, key)` binds the exact mutation principal and carries its observed target through publication. Root and peer creations only; fresh schema and typed installation validate the correspondence. | [Independent creation sites](../workspaces/worth-query/docs/authoring/independent-creation-sites.md) |
| Atomically create a retained audit beside a disposable selection | `creation.with_peer(entity, key, authoring_closure)` reuses typed initializers; `creation.link_from_path(path, relation, key)` binds a retained existing anchor. Reusing one site does not suppress independent peers. | [Independent creation sites](../workspaces/worth-query/docs/authoring/independent-creation-sites.md) |
| Assign or clear an input-selected existing entity reference | `body.replace_relation_from_input(relation, required_readonly_identity, member, key)` admits an original Option member, resolves through the native equality owner, and retains current/selected endpoints into one candidate. Nullable outgoing max-one relations only; same endpoint preserves its edge. | [Existing-reference inputs](../workspaces/worth-query/docs/authoring/existing-reference-inputs.md) |
| Link or unlink one input-selected existing edge idempotently | Typed `typed_body().toggle_relation_from_input(relation, required_readonly_identity, Input::target_input(), Input::linked_input(), key)` (low level: `body.toggle_relation_from_input(relation, identity, member, linked_member, key)`) resolves a required key through the native equality owner and observes whether that exact `scope -> target` edge exists. `linked = true` links only when absent; `false` unlinks only when present; repeats are no-ops. Any outgoing cardinality; an unknown target refuses before any effect. Requires Reads, Links and Unlinks on the relation. | [Existing-reference inputs](../workspaces/worth-query/docs/authoring/existing-reference-inputs.md#exact-edge-toggle) |
| Link a created record to itself | `creation.link_to_self(relation, key)` (typed or low-level creation builder) appends one created-to-created edge in the creating commit. The relation's endpoints must both be the created type and it must admit self edges: `self_edges = false` is refused at authoring with `ForbiddenSelfEdge` and again at fresh schema validation. | [Independent creation sites](../workspaces/worth-query/docs/authoring/independent-creation-sites.md#self-edges) |
| Replace a disposable current snapshot and retire its predecessor | `creation.replace_and_retire_from_scope(relation, key)` reuses the tracked native predecessor selection for atomic Unlink/Delete/Create/Link. Requires explicit Delete and one-to-one relation cardinality. Ordinary `replace_from_scope` still preserves the old entity. | [Retiring selection replacement](../workspaces/worth-query/docs/authoring/retiring-selection-replacement.md) |
| Preserve an unchanged disposable selection's actual identity | `creation.reuse_current_if_unchanged()` compares every declared field, including optional absence, through the native canonical-equivalence owner after input admission. Independent body effects still run. | [Complete-content selection reuse](../workspaces/worth-query/docs/authoring/complete-content-selection-reuse.md) |
| Create a record and its required child topology atomically | `creation.with_child(relation, key, authoring_closure)` declares flat prior-parent sites; `child.link_from_parent(relation, key)` adds an association from that same fresh parent. Existing native owners allocate all sites in the original admitted context and link retained created handles. | [Atomic child creation](../workspaces/worth-query/docs/authoring/atomic-child-creation.md) |
| Atomically write a computed value to a selected parent | `body.assign_value_at_path(path, required_field, &value)` retains the exact guard-free native path target and its destination-field dependency. Existing checked evaluation feeds the same candidate as scope/audit writes and signed creation. Captured AuditContext remains a preimage; certified Subject loci cannot be rewritten, including through aliases. | [Computed graph-target writes](../workspaces/worth-query/docs/authoring/computed-path-writes.md) |
| Write an exact Decimal from captured input | Use input assignments/initializers with a readable `ScalarAspectType::Decimal` field codec and its explicit native input profile; a transparently serialized string is borrowed exactly and validated before effects. Required and optional members are supported. | [Exact Decimal inputs](../workspaces/worth-query/docs/authoring/scope-field-operation-bodies.md#exact-decimal-inputs) |
| Write native dates, times, timestamps, UUIDs or inline bytes from captured input | Declare the field with a stock binding (`CanonicalDateApplicationValueBinding`, `CanonicalTimeApplicationValueBinding`, `CanonicalTimestampApplicationValueBinding`, `CanonicalTimestampTzApplicationValueBinding`, `UuidApplicationValueBinding`, `InlineBytesApplicationValueBinding`; also `I8`/`I16`/`I32`/`U8`/`U16`/`U32` and `CanonicalF32`/`CanonicalF64` bindings) and put the carrier (named from `decl::application_schema`), or `Option` of it, in the input struct. `CanonicalDate` provides proleptic Gregorian `from_ymd`/`to_ymd` and ISO-8601 `Display`/`FromStr` (including signed expanded years); `CanonicalTimestamp` provides UTC `from_ymd_hms_micros`/`to_ymd_hms_micros`/`utc_date`, expanded-year ISO-8601 `Display`/`FromStr`, and strict 4-digit-year RFC 3339 `from_rfc3339`/`to_rfc3339`, returning `CanonicalTemporalTextDenial` (`decl::application_schema`) on invalid calendar dates, times, offsets or out-of-range values. The selector recognizes only the carriers' exact serialized shape; bare `f32`/`f64` also remain accepted for float fields. Forged or non-canonical carriers (an out-of-range day count, a time past midnight, a UTC offset of a day or more, a NaN payload storage would normalize) refuse with `InputMismatch { member }` before effects, and bare numbers are never coerced. | [Native scalar inputs](../workspaces/worth-query/docs/authoring/scope-field-operation-bodies.md#native-scalar-inputs) |
| Compare dates or match text ignoring ASCII case in Foundation expressions | `ExpressionType::Date` (from `ScalarAspectType::Date` fields) supports `==`, `!=`, `<`, `<=`, `>`, `>=`, `min`, `max` and `clamp`; it has no arithmetic. `contains_ignore_ascii_case`, `starts_with_ignore_ascii_case` and `ends_with_ignore_ascii_case` take two Strings, fold only `A`-`Z`, and are metered and resumable exactly like `contains`/`starts_with`/`ends_with`. These are language V2: a draft or program that uses them records V2, while V1-only drafts and canonical identities are byte-for-byte unchanged. | [Expression language V2](../crates/worth-foundational/docs/FOUNDATIONAL_README.md) |
| Require captured input to match a parent's field | `body.expect_input_from_path(ApplicationQueryRootPath, field, member)` uses native forward/reverse/identity selection and tracked field comparison without changing the row's scope. Optional graph absence cannot match. | [Path-input guards](../workspaces/worth-query/docs/authoring/path-input-guards.md) |
| Retire dependent current snapshots when a source input changes | `body.retire_owned_selections_on_input_change(field, member, owners, selection, maximum_owners)` coupled to the exact body input write. Native observation retains every selection and publication unlinks/deletes atomically, preserving holders. | [Owned-selection retirement](../workspaces/worth-query/docs/authoring/owned-selection-retirement.md) |
| Require a stored field to equal captured input | `body.expect_input(field, "member")`, ordinary native body installation and owning execution. Required or optional field must be present; the original captured flat scalar is admitted through the field's installed codec. Query retains the comparison fact through publication. | [Captured-input guards](../workspaces/worth-query/docs/authoring/scope-field-operation-bodies.md#compare-a-field-with-captured-input) |
| Require an optional field to match an `Option` input | `typed_body().expect_optional_input(Field, Input::member_input())` (or `body.expect_optional_input(field, "member")`): `Some(v)` matches iff the stored optional field holds `v`, `None` iff it is absent; anything else refuses `SourceMismatch`. Archived as operation-body profile 44. | [Captured-input guards](../workspaces/worth-query/docs/authoring/scope-field-operation-bodies.md#compare-a-field-with-captured-input) |
| Recover a reversible action sub-step before committing | Use `CandidateWriter::with_savepoint` in an installed action. Nest the closure for subordinate work. A successful step survives native validation. A refusal or unwinding restores the staged candidate, its effects, and the grants issued inside the scope. `applied_savepoint_field` reads the unpublished value of a field admitted in the action's decision read set. External-effect actions and later applied envelope stages receive typed refusals. | [Action savepoints](build-an-application.md#recover-an-action-sub-step) |
| Keep a business value unique | Schema `unique_field(entity, field)` with an equality-queryable field, then the normal authored body or owning action. Relational installs a kind-scoped equality index, probes the candidate's assigned keys, and checks those keys again at publication. Query exposes collisions through `WorthQueryKeyedEntityRefusal`. | [Unique business values](../workspaces/worth-query/docs/authoring/scope-field-operation-bodies.md#unique-business-values) |
| Conditionally emit the exact operation input | `body.emit_external_input(effect, Some(native_condition))`, the operation's `.external_effect(effect, correlation_family)`, and normal `setup.operation_body::<Binding>()`. Met emits; Unmet/NotApplicable suppresses only that effect. Guard facts remain publication obligations. | [Authored conditional effects](../workspaces/worth-query/docs/authoring/conditional-body-effects.md) |
| Emit a typed ordinary effect from a declarative body | `.emit_effect(Effect::reference())` on the typed body builder (`typed_body()`), with `impl From<&Input> for Payload` and `emits(Effect)` on the `#[derive(WorthQueryAction)]`; register with `body_action(Binding, Delivery) as A { operation: def(); }`. Emits once in the body's commit after its writes, waking `live = effect(Effect, ..)` reads with no `OperationHandler`; payload is validated by its binding; archive body profile 43 carries it and older profiles refuse to drop it | [Scope access court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/scope_access_dx/shared.rs) |
| Emit graph data absent from the command or public DTO | `body.emit_external_query_context::<Binding, _, _, _, _, _>(effect, exact_query_definition, condition)`, a payload binding with Value `ApplicationQueryExpressionSnapshot`, `execute_with_expression_context()` and the actual `expect_source`. The query is parameter-free and ExactlyOne. Query funds/prepares once and publishes the ordinary outbox with all native source facts. | [Native query-backed effect payloads](../workspaces/worth-query/docs/authoring/conditional-body-effects.md#real-example) |
| Share one computed revision across business, audit and payload | `ApplicationOperationBodyValue::admit`, `body.assign_value`, `creation.initialize_value`, and `emit_external_evaluation` with `ApplicationOperationBodyEvaluationSnapshot`. Native Foundation evaluation prepares once and validates every installed destination codec. Unitless UInt64 results; at least one field sink. Computed scope bookkeeping may accompany signing, with old revision captured as AuditContext; computed signed-artifact initializers remain refused. | [Shared Computed Body Values](../workspaces/worth-query/docs/authoring/computed-body-values.md) |
| Index committed Public query rows | Declare an `ApplicationManagedIndexBinding` and exact Source/Probe contracts, install with `setup.managed_index`, then use authenticated `open_index`, explicit `rebuild_index` and ordinary `execute`. Supported probe contracts include stock native scalars (`String`, `InlineBytes`, `CanonicalDate`, `CanonicalTimestamp`, etc., metered through `NATIVE_INPUT_ADMISSION`), canonical JSON (`worth.canonical-json.v1`), and registered `BinaryValueDelegate` (`worth.domain-binary.v1`) bindings. Native retains each selected public cache and publishes a cold successor; pending World reads retain their genuine predecessor. A recovered cold managed index opens in `Created` state (refusing `execute()` with `NotReady`) and explicitly refills via `rebuild_index` directly at the restored head; sibling handles share eviction/close. Source requires Public disclosure and either Public authorization or conventional READ ability. Ability-authorized Sources require a current-only Parent; original Source READ support remains independent through cache use, expectations and correction history. Governed Parent entrances retain independent capability and READ admission. Consume managed row/result-set observations with request-bearing `expect_source`/`expect_result_set`. Complete Source dependencies include nonmatches and empty membership. Handles retain their installed provider version, runtime, branch and full-generation scope. Prefix and closed-box providers use the same Decl/Host contract. Nodes and summaries require `Clone`, allowing owned exact summaries such as heap-backed rational bounds; read-only node, summary and predicate callbacks borrow their inputs. Repeated required text reads (including domain values convertible into `String`) use `SourceRow::with_text(selector, callback)` to borrow invocation/image-confined decoded text with per-use admission. | [Construct committed provider indexes](build-an-application.md#construct-committed-provider-indexes) |
| Declare newest-first event-chain membership | `ApplicationDerivedRelation::ordered_events(previous, introduces, retires)` accepts typed stored Event->Event and Event->Row references. The named recipe survives canonical identity, portable archive and actual Native registry installation. Native proves the physical chain and folds retirement before introduction; malformed chains retain a typed refusal. Native pinned acquisition preserves narrowing caller stops and failed-read work/read receipts. Named recipes can enter physical query root paths and maintained Sources through `forward_derived`/`reverse_derived`; private CAD adoption and its scale evidence remain unfinished. | [Derived relation meaning](../workspaces/worth-query/docs/domain-capabilities/canonical-graph-obligation-progression.md#derived-relation-meaning), [typed recipe evidence](../plans/WORTH-query/milestone-9.19-phase6-query-ordered-event-evidence.md), [controlled acquisition evidence](../plans/WORTH-query/milestone-9.19-phase6-controlled-derived-read-evidence.md) |
| Select physical roots through a named derived source | `ApplicationQueryRootPath::from(scope).forward_derived(source)` and `reverse_derived(source)` preserve the Derived namespace, registered Native handle and complete positive/negative support. Compose ordinary query paths with physical hops and guards. Maintained Sources retain their existing guard/predicate restrictions. Ordinary queries, maintained Sources, watches and Source expectations consume the same acquisition. Equal rendered rows cannot erase changed physical history. Projected source domains and Derived closure steps refuse at this entrance. | [Derived query root paths](build-an-application.md#derived-query-root-paths), [root-path evidence](../plans/WORTH-query/milestone-9.19-phase6-derived-root-path-evidence.md) |
| Qualify an index's complete Source structure | Declare `ApplicationManagedIndexSourceStructure::BinarySourceTree` and implement the provider's `decompose` callback. Query checks actual node/Source bijection and connected acyclic topology before retaining the root, then carries it through local warm edits. Opaque providers remain conservative. This does not qualify candidate completeness, pruning, refined influence or live predicate routing. | [Construct committed provider indexes](build-an-application.md#construct-committed-provider-indexes) |
| Execute complete exhaustive provider membership | Declare `ApplicationManagedIndexMembership::ExhaustiveSourceTree` with `BinarySourceTree`; implement `validate_probe` and the pure `matches_source` predicate. Query visits every checked Source region, selects/emits genuine rows and refuses interrupted partial traversal. v1/v2 retain candidate-only membership. This explicit full traversal keeps complete Source dependencies and provides no pruning, locality, exact-contact or narrowed-footprint authority. | [Construct committed provider indexes](build-an-application.md#construct-committed-provider-indexes) |
| Prune checked managed Source subtrees | Declare `CheckedSummarySourceTree` with `BinarySourceTree` and provide the pure `Summary` algebra. Relational verifies Source/child summaries bottom-up over Query's checked topology. Query propagates Native Source changes through all ancestors before root retention. Summary row lookup is confined to the actual region. Query owns visit/skip and genuine-row matching; mismatch or interrupted work refuses. Prefix extrema and closed-box unions use the same contract. Complete conservative Source dependencies remain; this supplies no exact-contact, retained predicate-routing or narrowed-footprint authority. | [Construct committed provider indexes](build-an-application.md#construct-committed-provider-indexes) |
| Build a checked text-prefix, 1D interval, or 2D/3D box managed index with derived binary probes and one-call cold reopen | Declare binary probe structs with `decl::WorthBinaryValue` (`#[worth_binary(namespace = "...", version = 1, validate = ...)]` or `#[worth_query(identity = "...")]`, fixed-width canonical fields, version byte, admission metering), index bindings with `decl::WorthManagedIndex` (`#[worth_index(schema = ..., record = ..., source = ..., probe = ..., kind = text_prefix\|interval_1d\|box_2d\|box_3d\|custom(...), namespace = "...", version = 1)]` with checked `BinarySourceTree` + `CheckedSummarySourceTree` + `Native { cold: AdmitRebuild }` defaults), and managed-index queries with `decl::WorthQuery` (`managed_index = Index` + `#[worth_query(probe)]`). Register indexes declaratively via `managed_indexes: [...]` (or `managed_index(Index) { provider: expr; [watches: true;] };`) in `worth_query_application_program!` / `worth_query_application_contribution!`, or install one of the four stock checked adapters in `host::ordered_index` (`WorthQueryTextPrefixIndex`, `WorthQueryInterval1DIndex`, `WorthQueryBox2DIndex`, `WorthQueryBox3DIndex`, built on `WorthQueryOrderedIndexAdapter` with stock `WorthQueryInterval1D`/`WorthQueryBox2D`/`WorthQueryBox3D`/`WorthQueryBox2DF64`/`WorthQueryBox3DF64` or custom `WorthBinaryValue` probes, half-open or closed overlap, and optional `.with_predicate_routing()` for live watches), or wrap a custom `WorthQueryOrderedIndexDomain` (bounded `Copy + Eq` summary, `WorthQueryOrderedSlotBounds`, `read_ordered_field`, and metered text/prefix helpers) in `WorthQueryOrderedIndexAdapter::new`. On startup or cold reopen, call `request.query(q).ensure_index_ready::<Index>()` (or `_governed`/`_approved`), which opens the index and rebuilds ONLY when status is `Created`, returns warm `Ready` handles without reading Source, and refuses `Evicted`/`Failed`/budget/authority denials honestly. | [Construct committed provider indexes](build-an-application.md#construct-committed-provider-indexes), [Hard DX acceptance courts](../workspaces/worth-query/crates/worth-query-court-decl-host-single-source/tests/worth_query_court_decl_host_single_source/managed_index_hard_dx/courts.rs), [Ordered index adapter courts](../workspaces/worth-query/crates/worth-query-court-decl-host-single-source/tests/worth_query_court_decl_host_single_source/ordered_index_adapter/courts.rs) |
| Refine a derived managed index's coarse candidates | Use `#[derive(WorthManagedIndex)]` with `kind = custom(provider)` and `refinement = Some(ApplicationManagedIndexRefinement::row_local(..))`. Implement `WorthQueryManagedIndexRefinementProvider` on the provider and register the derived index through the contribution's `managed_indexes` | Stock text-prefix, interval and box kinds refuse refinement at compile time. Refined reads return only rows that satisfy the provider's exact predicate |
| Fold an ordered Relational index over a key range | Implement `RelationalAugmentedIndexDomain` with a bounded `Copy` summary and an associative combine operation, then build a retained `RelationalAugmentedIndex` under the original Execution request. Stock `TextPrefixDomain` and `AxisBoxDomain` supply their own algebras. Call `summary(range, &work)` for a key interval or `root_summary(&work)` for the whole image. The range read uses two AVL boundary paths and cached subtree summaries. It preserves key order and returns `None` for an empty interval. Use a composite key ending in a stable row identifier to distinguish rows with equal domain keys. | [Relational index facade](../crates/worth-relational/src/facade/indexes.rs) |
| Index Optional (`Option<T>`) fields sparsely | Declare the field `Option<T>` on the `#[derive(WorthQueryRecord)]` and `#[derive(WorthQueryRow)]`, then use the same `kind = text_prefix(Row::field())` / `interval_1d(Row::start(), Row::end())` / `box_2d` / `box_3d` on `#[derive(WorthManagedIndex)]` (stock adapters accept Required or Optional selectors through sealed `host::ordered_index::WorthQueryOrderedKeyField` / `WorthQueryOrderedTextKeyField`). A row whose key or any endpoint is `None` contributes the empty summary, never matches a probe and never routes a watch; `None <-> Some` edits move it in and out of probe and watch results; cold rebuild agrees with warm maintenance; required-field indexes are unchanged; the Source query may itself declare `live = whole_result`, so one query backs the indexes and `session.subscribe_owned` | [Sparse index court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/sparse_index_dx/mod.rs) |
| Retain checked managed traversal coverage | Exhaustive and checked-summary strategies record the actual visited cut. Query checks root, parent/child coverage, Source dispositions and the matched-slot bijection before its receivers release slots. The private executable issuer and actual borrowed Source/root, probe and read-session correspondence bind consumption. Public Source observations retain the verified frontier; Native committed/proposed correctness reads require complete evidence. Rebuild shape stays outside semantic Source equality. The supported Public maintained-watch profile adds inverse routing; explicit row-local exact refinement uses separate complete evidence; finer field influence remains unfinished. | [Construct committed provider indexes](build-an-application.md#construct-committed-provider-indexes) |
| Page a governed ordered child collection | Declare an ExactlyOne root with one ordered Many continuation collection and pinned support. `page_governed` / `resume_governed` (or `_approved`) freshly admit current capability and independent READ before all page metadata. Hidden ordering inputs need Ordering/Pagination influence and permitted hidden outputs stay omitted. Move-only tokens retain the exact old World/parameters/Native ordering generation; denial consumes the token. Requested width cannot widen the binding maximum. Managed root selection plus continuation remains a typed declaration refusal. | [Protected continuation pages](build-an-application.md#protected-continuation-pages) |
| Watch a complete maintained Parent | Implement the pure `WorthQueryManagedIndexPredicateProvider` on the forward provider; configure `setup.managed_index_with_predicate_routing`, declare Public Parent Live eligibility, then call `watch_index::<Index>()`. Initial full read and registration join the actual World image. Each fresh `next_watch` request admits the complete original Parent before metadata; Delivered carries separate notification B and current full read/receipt C, acknowledging only B. Query owns inverse routing, exact close and bounded queue custody. Projected root filters use conservative candidate routing; separately declared exact refinement uses the same row evaluator for each actual record mode. Unsupported/untracked, candidate-only and continuation profiles refuse. Whole-Source correctness dependencies remain. | [Construct committed provider indexes](build-an-application.md#construct-committed-provider-indexes) |
| Refine complete managed candidates exactly | Declare a separately versioned row-local `REFINEMENT`, implement `WorthQueryManagedIndexRefinementProvider`, and install the same provider through `managed_index_provider(...).with_refinement().install()`. Explicit Parent `managed_index_refined` and Native `refined_managed_index` preserve candidate access as a distinct meaning. Query verifies the full candidate cut, evaluates every genuine candidate once, and retains all decisions plus the accepted subset before release. Empty candidate sets still validate the probe; domain/controlled refusal cannot become empty success. Exact Parents require full Source/Parent projection correspondence. Governed exact inputs require membership influence even without Live. Qualified complete Native-maintained Parents may retain the verified candidate influence described below with actual passive audience correspondence; unsupported profiles remain conservative. | [Construct committed provider indexes](build-an-application.md#construct-committed-provider-indexes) |
| Watch a governed maintained Parent | Use `watch_index_governed` / `next_watch_governed` (or `_approved`) with the actual capability, operation and original purpose input. Every call freshly admits capability and independent Parent READ before metadata or ACK. Query retains exact passive request correspondence without an old grant/decision; revoke/regrant can retry the same queued notification. All projected provider inputs require explicit membership and Live influence, combined with the exact Source/Parent profile. Permitted hidden values remain omitted through normal disclosure projection. | [Construct committed provider indexes](build-an-application.md#construct-committed-provider-indexes) |
| Preserve qualified managed Source expectations across irrelevant edits | Complete Native-maintained Parents with the installed full projection profile and actual passive audience correspondence retain every actual candidate body, including exact rejects, plus complete negative coverage and exact decisions. The same installed forward provider verifies only the target cut; shared complete bodies provide the fast path and nonshared bodies require paid exact occurrence/dependency/full one-hop projection comparison. Commitments only shortlist equality; restored content never proves authored-history cancellation. Independent ordinary field/adjacency revision facts can still refuse populated observations. Ordinary source/result-set expectations pin the checked target through Native commit preflight. Typed provider/refusal/request causes survive comparison. Qualified governed captures retain full passive use/disclosure without old READ; unsupported profiles remain whole-Source. Qualified semantic identity and actual output reuse cover unchanged complete candidate inputs; qualified canonical input cutoff is documented below; qualified Public prefix and indirect box/contact correction uses actual canonical history, historical predicate relevance, genuine performed cancellation and strict paired support. | [Currentness evidence](../plans/WORTH-query/milestone-9.19-phase4-currentness-evidence.md) |
| Reuse outputs of a qualified managed Source | In the supported Public producer pipeline, full candidate content, including exact rejects, supplies descriptive semantic identity. Actual complete capture/cell/body comparison and retained output verification decide reuse under fresh READ/disclosure. Reused committed output retains its original receipt with zero producer contacts; successful regeneration still requires the declared lifecycle. Exact-current retained one-shot reads keep read-only custody; moved historical images refuse. Typed managed Source read errors remain available on output demand/availability denials. | [Semantic reuse plan](../plans/WORTH-query/milestone-9.19-phase4-semantic-reuse-plan.md) |
| Avoid a managed producer handler for equal canonical input | Qualified complete Public captures retain fresh invocation custody and compare complete candidate IDs/decisions plus outer field/relation membership and exact query affinity. The existing installed-input, decision-context, handler-prefix, consumed-output and Native witness gates decide StableReused. Conservative stable rows carry authentic output facts and retain full verification, with no clean equality links or downstream discharge. Changed inputs, generations, incomplete/restored or unqualified captures do not qualify. | [Selected-membership plan](../plans/WORTH-query/milestone-9.19-phase4-membership-plan.md) |
| Retain governed managed influence without retaining READ | The actual authorization/disclosure owner checks session, installed capability, query/parameters and principal/scope, then retains paid passive full capability-use and admitted disclosure meaning under the exact installed Parent. Tagged canonical Source material separates different audiences; full passive bodies remain compared. Hidden/rejected candidate inputs stay influence despite omitted DTO fields. Fresh public query/watch/disclosure still admits current capability and independent READ; descriptive mutation expectations do not replay a Query grant. Governed producer/output-demand readmission and canonical cutoff remain unqualified; their selected execution mode still refuses governance. | [Governed influence plan](../plans/WORTH-query/milestone-9.19-phase4-governed-plan.md) |
| Check managed membership qualification and limits | Both providers have complete coverage, exact-refinement, protected metadata and maintained-watch courts. Genuine empty-read/entrant interference refuses stale registration; equal-value commits preserve rows without promising notification suppression; completed recovery replay preserves World/provider/notice state. The Phase4 currentness row above qualifies complete maintained Parents with the supported projection/predicate profile and actual Public or governed passive audience. | [Phase 3 evidence and supported contracts](../plans/WORTH-query/milestone-9.19-phase3-closure.md) |
| Locate a checked predecessor Source node | In a BinarySourceTree warm edit, `nodes.before_source_node(slot)` uses the existing qualified Source correspondence and original request to locate that occurrence's node. Ordinary staged `get` still checks liveness; read its old key before editing the occurrence. Cold/opaque and missing/foreign slots refuse. This adds no Source projection, second provider locator, READ or publication authority. | [Construct committed provider indexes](build-an-application.md#construct-committed-provider-indexes) |
| Prepare structural candidate Source changes in an installed invariant | Resolve the typed derived relation binding; `planner.prepare_derived_relation_changes(&binding)` retains Native-issued paired Source custody in the rule Scope. `context.derived_relation_changes(&binding, &prepared)` reborrows only at that exact proposal/version/definition and current audience. Structural before/after pullback retains empty support. Declare the complete read and affected kinds; this structural loan does not admit scalar row reads or index-root publication. | [Candidate Source custody](build-an-application.md#prepare-candidate-structural-source-changes) |
| Read the Source rows Native observed changing a Source-scoped invariant's scope | In `prepare_scope`, after `let prepared = planner.retain_managed_index(&index)?`, call `planner.proposed_observed_source_rows(&prepared, &entity_binding)?` or `planner.committed_observed_source_rows(&prepared, &entity_binding)?`. They lend the Source's exact delta for this invocation's scope, recorded once by the provider owner's maintenance in the invariant's logical observation: rows whose materialized entry the proposal added or changed (proposed side), or removed or changed (committed side). Rows are typed and in entity order. Unchanged rows are never lent, a suspension that leaves the logical Source unchanged lends nothing, and a reused unchanged root carries an empty delta. A scope born after an ordered predecessor lends its delta relative to the predecessor's logical membership: the rows it introduces or whose facts differ from the predecessor's, with retirement winning and inherited unchanged rows never lent, whether or not the predecessor's index is resident. A newly built scope with no ordered predecessor lends every member. The read goes through Native's admitted Source read for this exact invocation and observation: a handle kept from another scope, or from an earlier proposal, is refused. It exists only on the planner, where the rows are also admitted for evaluation. `planner.observed_scope(&prepared, &entity_binding)` mints the invocation's own scope as a typed entity of the Source's scope kind, admitted for evaluation, through the same checks; a wrong kind or a kept handle is refused. Never rebuild this routing, or the scope, from touched rows or ancestry walks. | [Nested Source court](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/managed_index/maintained/nested/court/observed_rows.rs), [ordered birth court](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/managed_index/maintained/events/court/observed_rows.rs), [reuse-mode court](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/managed_index/maintained/event_variants.rs) |
| Maintain a provider Source across public and candidate reads | Declare the invariant's `managed_index_source` and cold policy; select `SOURCE_SCOPE = OrderedPredecessor` for birth sharing through one forward `ordered_events` membership with a to-one order relation, retaining exact provider program/version and independent read admission; install the same provider and implement `update` over real before/after occurrences. Native prepares every affected scope before validation, including unopened scopes. Use `DecisionReader::index_query` for a freshly admitted committed read and `retain_managed_index`/`context.managed_index` for exact Native candidate observations. Committed opens attach maintained roots without a cold build. Whole-Source dependencies include nonmatches and empty membership; source availability and READ remain independent. Unsupported Source shapes refuse installation. | [Maintained invariant Sources](build-an-application.md#maintain-a-provider-source-for-an-invariant) |
| Observe managed Source evidence in courts | Use Host `facade::certification::measure_certification_request` with the original SDK request for accepted charged work, including node visits and provider work. `WorthQueryCertificationManagedIndexRuntimeExt::observe_certification_managed_index_pages` explicitly scans current registered Native branch images, counting distinct immutable provider node pages per Source program across retained scopes. It excludes directory/Source-row storage and images held only by historical pins; it grants no read authority and is never ordinary commit work. | Host certification facade |
| Project nested maintained Source rows | Declare matching finite Source/Parent relation forests with existing typed nested shape builders. Native preserves forward/reverse physical occurrences and complete descendant/empty dependencies; candidate influence, expectations and watches consume the full declared tree under original controls. OptionalAspect Source fields are supported at the root and every nested level through ordinary `optional_aspect_field` rows, preserving aspect absence separately from optional child absence. Child predicates remain unsupported. No new Source READ, historical policy or CAD authority follows. | [Nested Source profile](build-an-application.md#construct-committed-provider-indexes) |
| Retain correlated native query values for expressions | `request.query(intent).execute_with_expression_context()`; inspect `observed_source.expression_context()`. Exactly-one one-shot result; values stay attached to recursive dependencies before any domain projector. The original row or `result_set_observation()` supplies them through `expect_source` or `expect_result_set`; these source contracts remain distinct. | [Native expression contexts](../workspaces/worth-query/docs/authoring/native-query-expression-contexts.md) |
| Inspect nested snapshot data in a pure payload codec | `ApplicationQueryExpressionSnapshot::field_path(&["owner", "name"])` follows actual nominal record types and schema field order, unwraps intermediate optional-one records, and preserves a final option. `ExpressionValue::record_fields()` distinguishes records from lists/entries. Lists are never implicitly indexed. | [Native expression contexts](../workspaces/worth-query/docs/authoring/native-query-expression-contexts.md#inspection-and-debugging) |
| Require correlated native query information | `operation.requirement_operands().query_context::<Binding, _, _, _, _>(name, query_definition)` consumes the exact parameter-free, exactly-one query declaration. Supply its sealed source with `expect_source` to guidance and execution; native facts remain publication obligations. | [Authored context requirements](../workspaces/worth-query/docs/authoring/native-query-expression-contexts.md#real-example) |
| Require values across a related collection | `operation.requirement_operands().outgoing_field_values(name, relation, child_field)` binds a tracked `List<Value>` or `List<Option<Value>>`; use the existing Foundation expression for length and all/any. Same requirement drives guidance and mutation admission, with membership/liveness/field publication dependencies | [Related-item values](../workspaces/worth-query/docs/authoring/scope-field-operation-bodies.md#require-values-on-every-related-item) |
| Return the scope, one selected outgoing subject or a created row from an authored body | `decl::application_schema`: `body.preserve_scope_output::<Binding, Role>()`, `body.preserve_related_output::<Binding, Role>(relation)` (Preserve/ExactlyOne), `creation.create_output::<Binding, Role>()`; read the real receipt's `outputs_of::<Contract>()?.entity::<Role>()?`. Related selection is tracked once and retained through publication; replay preserves original identity. | [Scope-bound operation bodies](../workspaces/worth-query/docs/authoring/scope-field-operation-bodies.md#stable-entry-points) |
| Supply original typed inputs for native workflow needs | `WorthQueryWorkflowOperationInputs::new(program_runtime)`, then `.with::<InstalledAction, _>(description)` for a binding-wide entry or `.with_at::<InstalledAction, _>(&qualified_input_node, description)` for an exact node, and `select(workflow, &required)`. Distinct qualified nodes may retain the same binding; ambiguous overlap is refused. Native needs select order and existing owners retain all custody. Source-completion actions only. Accept an opaque completion with `prepared_advance.accept_selected_operation(completed_selection)`; the occupied native owner retains fresh admission, exact receipt checks and cleanup on every refusal. This roster does not supply heterogeneous proposal target inputs: ordinary `OperationInput` edges still require the same portable type and exact source-proposal input identity. | [Workflow operation inputs](../workspaces/worth-query/docs/foundations/workflow-operation-inputs.md) |
| Declare features and a program | `decl::application_program`: `ApplicationFeatureSpec::root::<S, F>()…finish()`, `impl ApplicationProgramDefinition`, `ApplicationProgramAuthoring::<S, P>::begin().validated_program()`; reusable input vocabularies name the sealed `ApplicationFeatureInputsShape<S, TargetFeature>` bound for their actual target, using the existing SDK leaf/list shapes | [Build §3](build-an-application.md#3-declare-features-and-the-program) |
| Select complete feature schema, runtime, contracts, spec and output projections once | Host `worth_query_application_contribution! { pub feature Definition<S: Binding> for Feature => Runtime { ... } }` (plus `host::worth_query_application_program!` to collapse `ApplicationFeature`, `ApplicationSchemaContribution`, `WorthQueryApplicationContribution`, and `ApplicationProgramDefinition` into one declaration); `Definition<MySchema>` targets one concrete schema, and further type parameters plus a `where` clause declare a family such as `OperationFamily<S: Bound, O: Operation> for OperationFeature<O>`. Typed `query(Binding) { definition: expr; }`, `action name(Binding, Delivery, HandlerType)`, `body_action(Binding, Delivery)`, `body_action_ref(Binding, Delivery)` (each accepting optional `as ActionAlias` for its `ApplicationActionReference` type alias) and `required_pair name(Roles, InitialHandler, PreserveHandler)` members drive every projection, and `invariant(Marker) { definition: expr; rule: factory; }` declares an application invariant and installs its rule in the same entry (no hand-written feature definition); the generated definition implements `Registration<Schema>` directly. The generated runtime is built by member name for features with many actions: `Runtime::builder().ship(ShipHandler).receive(ReceiveHandler).build()?` (one setter per handler action, `build()` refusing a missing handler with the installation denial; required pairs are `builder(..)` arguments), keeping positional `Runtime::new(..)` and `Default` when every handler is `Default`, so no positional constructor trips `clippy::too_many_arguments` in the application. Several features compose as one flat tuple of 2 to 12 definitions: `feature_definition: (Orders, Stock, Billing, Shipping, Admin)` configured from the tuple of their runtimes, with outputs nested exactly as right-leaning pairs. A body action installs its authored body through the contribution's `operation_body` owner and takes no handler; ownership, missing-body and duplicate refusals are unchanged. `ApplicationFeatureDefinition` composes specs/schema/actual roots; `WorthQueryFeatureDefinition` composes explicit configuration and existing installation. The existing required pair and role runtimes preserve native lifecycle ownership. Repeated identical delivery roots deduplicate before flattening; distinct-root connection conflicts still refuse. | [Complete feature definitions and required roles](build-an-application.md#required-initial-and-preserve-output-roles), [Declare each fact once](build-an-application.md#declare-each-fact-once), runnable `topology_entry/examples/required_feature.rs` |
| Share principal, idempotency and denial clauses across bindings | `decl::application_schema::ApplicationBindingContext<Schema>` declares them once; `context Context,` after the schema in `decl::worth_query_mutation_binding!` or `decl::worth_query_query_binding!` resolves every omitted clause to it, and a clause written on the binding wins. `intent Intent => input_of,` after the context binds a distinct intent to an input several operations share. Both spellings install the same canonical schema. | [Declare each fact once](build-an-application.md#declare-each-fact-once) |
| Derive an action, query or feature's identities from one root | `decl::application_identity::ApplicationIdentityNamespace::new(root)?` derives `root.input`, `root.binding`, `root.request`, `root.result`, `root.slot.<field>` and the other `ApplicationIdentityRole`s; `with_override(role, wire_id)` keeps an existing identity; malformed, overlong or colliding identities refuse with `ApplicationIdentityNamespaceDenial`. In declarations, `decl::worth_query_identity_namespace!` and `decl::worth_query_identity!(NS, binding)` evaluate the same constructors at compile time. Several declarations share one namespace through `member(segment)` (`root.<member>.<role>`; reserved role/`slot` segments, nested members and members with overrides refuse); the derives take `namespace = NS, member` (snake_case item name) or `member = ".."`, lowering through `decl::worth_query_identity_member!`. | [Declare each fact once](build-an-application.md#declare-each-fact-once) |
| Register native scalar codecs for a fragment | `fragment::NativeScalars` as `Fragment::Bindings`, or `decl::worth_query_native_scalar_bindings!(pub Codecs)` plus explicit `Scalar<T>` impls for principal, content, entity-reference, unit-bearing or structured codecs. Covers bool, integers, String, InternedString, date/time/timestamp, UUID, canonical floats and inline bytes; their carriers (`CanonicalDate`, `CanonicalTime`, `CanonicalTimestamp`, `CanonicalTimestampTz`, `CanonicalF32`, `CanonicalF64`, `InlineBytes`, `InternedString`) are named from `decl::application_schema`. | [Declare each fact once](build-an-application.md#declare-each-fact-once) |
| Declare schema markers, relations, records, projections, queries and actions from one Rust item | `decl::WorthQuerySchema`, `decl::WorthQueryRelation`, `decl::WorthQueryRecord`, `decl::WorthQueryProjection`, `decl::WorthQuery` and `decl::WorthQueryAction` (also re-exported by `host`) expand only into the public declaration traits and macros: schema roles and relation integrity laws, aspect records with zero-string field selectors (`Row::select_<field>()`, `Row::<FIELD>`, `Aspect::<field>()`, `Aspect::<FIELD>`) beside column aliases, projection slots and relation traversals, queries omitting `parameters NoParameters` (`UnitApplicationValueBinding`) with `Many`/`Public`/`CurrentAndPinned`/`OneShot` defaults, actions with `scope_value` or a constant `scope_const = expr` (fixed-duty actions), smart `body` defaults, typed `<field>_input()` accessors for `OperationRef::typed_body()`, and `validate = path::to::check`. Identities come from an `ApplicationIdentityNamespace`; `name`, `column`, `slot` and namespace overrides keep existing wire identities. Derived and hand-written members mix in one schema and declare byte-identical canonical schemas. Malformed attributes fail at the offending key. | [Derive declarations](build-an-application.md#derive-declarations), [macros court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/macros/mod.rs) |
| Declare distinct captured workflow target inputs | `graph.captured_operation_input(&proposal, &target)` and the component equivalent declare exact control/guarded correspondence. `prepare_workflow_proposal_with_inputs(workflow, instance, &inputs)` publishes complete original target contracts through native proposal/replay/first-effect owners. Archive profile 8 carries the new edge; unchanged definitions keep profile 7. Recorded-actor admission and recovery retain the original proposal correspondence and require fresh grants. In-memory owning execution, not a durable whole-command runner. | [Workflow operation inputs](../workspaces/worth-query/docs/foundations/workflow-operation-inputs.md) |
| Keep application data on disk (Home lifecycle in one page) | Open a `Directory(path)` Home through `host::WorthQueryApplicationHomeRequest`, write with stable idempotency keys, close with `home.close(&request)`, reopen in a fresh process, and discard with `host::discard_home`. The guide also lists crash behavior and the typed refusals. | [Use an Application Home](application-home.md) |
| Share one Directory Home scope with authenticated remote collaborators (read/watch delegation) | Implement `host::shared_access::WorthQuerySharedAccessProgram<Schema>` (using bounded `RemoteBinaryCodec::encode_remote_bounded` over `RemoteByteWriter`) by declaring your grant/revoke mutation intents, scope, capability, and live query types. On the single-owner Home, call `home.grant_scope_access(scope, principal, ScopeAccess::read_and_watch())?` and `home.revoke_scope_access(grant.id())?` — `worth-query-host` executes those mutations directly through WORTH's mutation runtime and mints `ScopeAccessGrant` only after a genuine published commit receipt with non-zero durable record changes. Call `home.serve_remote(bind_addr, auth_config)?` for a caller-driven, strictly nonblocking, loopback-only (`127.0.0.1` / `::1`, refusing non-loopback addresses) TCP/framed host with single-pass HMAC-SHA256 tokens bound to `HomeIdentity` and optional `HomeIncarnation`, `MIN_MAX_FRAME_BYTES` minimum frame enforcement, per-tick dispatch quotas, pre-allocation-capped response streaming, intersected native row limits, native admitted watch resource `EntityId` comparison at open and every poll, read-only watch observers (`active_watch_count`, `active_watches`), and watch reclamation via owner progress (`serve_pending`, `serve_once`, `reap_expired_watches`) on disconnect or token expiry. For cross-host access, tunnel loopback over an authenticated encrypted transport (TLS/mTLS, Tailscale, or SSH) or drive `handle_frame` over an encrypted channel. Collaborators connect via `WorthQueryRemoteClient::connect(addr, token)?` and call `remote.query(..)` and `remote.watch(..)` (`watch.poll()`, `watch.close()`), observing immediate fail-closed typed refusals upon revocation, ungranted scopes, or tampered/expired tokens. Every request — including `WatchPoll` and `WatchClose` — authenticates the bearer token first: on Directory Home reopen, earlier incarnation-pinned tokens fail closed with `StaleIncarnation`, and unpinned tokens fail closed with `IncarnationPinRequired` when `RemoteAuthConfig::with_require_incarnation_pin(true)` is enabled. When pinning is optional, valid unpinned tokens bound to the same `HomeIdentity` continue to authenticate on the reopened Home, and once authenticated, prior incarnation-bound `RemoteWatchId` handles always fail closed with `WatchNotFound` without aliasing replacement watches opened after reopen. | [Shared Scope Access guide](application-home.md#shared-scope-access), [Host shared-access facade](../workspaces/worth-query/crates/worth-query-host/src/facade/shared_access.rs), [SharedAccess TLA+ spec](../specs/tla/shared_access/SharedAccess.tla), [Integration court & 64-seed DST](../workspaces/worth-query/crates/worth-query-court-decl-host-integration/tests/worth_query_court_decl_host_integration/host/shared_access/mod.rs) |
| Install or reopen an application Home | `host::WorthQueryApplicationHomeRequest::new(..)` supplies the location, validated program, roster, schema, configuration, build UUID, limits and initializer; `open_in_advancement(&phase)` returns the owning Home. Borrow `home.runtime()` to serve. A changed recorded program/schema requires a transition; inspect `refused.transition_required()` for the typed recorded and requested bindings. | [Build §4](build-an-application.md#4-install-or-reopen) |
| Edit a Directory Home's program or schema | Supply the actual old recipe with `successor.with_program_transition(predecessor, resources, author)`. The bounded read-only author returns the complete `WorthQueryHomeProgramTransitionPlan`; the Host records its intent, publishes positioned relational steps and acknowledges the binding before service. Fresh/current Homes skip the author; a completed transition closes and reopens with the successor alone. Inspect the owning refusal's `phase()`. Reopening an interrupted or process-killed relational transition with the same successor transition request resumes it (a changed plan refuses `TransitionPlanDrift`, a different successor `TransitionPending`); authored Signal programme migration remains deferred to its later migration phase. | [Directory development workflow](build-an-application.md#development-workflow-for-directory-homes), [Host transitions](../workspaces/worth-query/crates/worth-query-host/README.md#development-workflow-with-program-transitions) |
| Upgrade a Directory Home in-place (`v2 -> v3`) declaratively | Declare the transition with `decl::worth_query_program_transition!` (also in `host::program_transition`), naming `from`/`to` schemas, programs, versions, retained/added entities, typed `RecordSelection` default backfills, and managed index rebuilds; then open with `host::program_transition::open_directory_with_transition::<T>(&phase, predecessor, successor, config)` (or `open_directory_with_transition_and_step` for a custom step). Returns `WorthQueryTransitionOpenOutcome::{CreatedFresh, OpenedCurrent, UpgradedInPlace}` and fails closed on downgrades (`Declaration(DowngradeRefused)`), wrong predecessor (`PredecessorMismatch`), missing transition (`transition_required()`), and budget/cancellation stops (`BudgetOrCancellationStopped`, leaving the source Home intact). A successor may declare `#[derive(WorthManagedIndex)]` indexes; the upgraded Home readies them from the retained records. Modeled in `specs/tla/program_transition/ProgramTransition.tla` and certified by a 64-seed Directory Home DST. | [In-Place Program Upgrades](application-home.md#in-place-program-upgrades-v2---v3--zero-boilerplate-build-identity) |
| Resolve an application build identity without a custom `build.rs` | Call `decl::worth_query_default_build_id!()` (or `host::program_transition::worth_query_default_build_id!()`) or `WorthQueryApplicationHomeBuildIdentity::package_default(option_env!("WORTH_IMPLEMENTATION_BUILD_ID"), concat!(env!("CARGO_PKG_NAME"), "@", env!("CARGO_PKG_VERSION")))`. Honors explicit `WORTH_IMPLEMENTATION_BUILD_ID` overrides for CI/release builds (failing closed if invalid) and derives a deterministic nonzero UUID from Cargo package name + version otherwise. | [In-Place Program Upgrades](application-home.md#in-place-program-upgrades-v2---v3--zero-boilerplate-build-identity) |
| Identify a rejected operation declaration dependency | `decl::application_schema::ApplicationSchemaDeclarationDenial` preserves `MissingOperationProgramDependency`, `MissingOperationDecisionReadDependency` and `MissingOperationMutationPreconditionDependency` with owned `operation` and `ApplicationOperationDependencyLocus`. Target loci carry the original typed field/relation/precondition; whole-body failures remain explicitly `Body`. | [Declaration failures](build-an-application.md#45-declaration-failures) |
| Configure invalidation retention | `host::runtime::WorthQueryInvalidationResources::new()` takes no policy. The subscription retains every delivered position, so no reader falls outside a window or reconstructs to catch up. | [Build: invalidation retention](build-an-application.md#invalidation-retention) |
| Reclaim retired physical storage | `runtime.try_reclaim_retired_storage(&phase)` borrows the same application's advancement and original request controls. The installed retention policy governs reclamation; typed stops preserve actual completed progress. Save the result outside the advancement callback to retain it across a final request refusal. | [Storage retention](../workspaces/worth-query/docs/execution/storage-retention.md) |
| Inspect retained owner footprints for certification | Import `WorthQueryCertificationCostRuntimeExt` from `worth-query-cert-replay::facade`; call `runtime.observe_certification_retained_storage(&phase)` outside warm timing. It unions actual current/retired root allocations and reports resident catalog owner footprint separately. Busy, cold or unlinked owners return refusal. Catalog nested conventions and excluded transient/index/allocator storage prevent treating the result as heap or peak usage. | [Scope and usage](../crates/worth-relational/API_OVERVIEW.md#retained-owner-footprints) |
| Diagnose Native settlement-admission work | Capture `RelationalMvccCostScope` through Relational's inspection facade before the operation, then call `runtime.observe_mvcc_counters(&scope)`. Read `canonical_settlement_route_visits()` as actual runtime-wide candidate examinations, including other branches; retained-root maintenance is separate. | [Cost observation](../crates/worth-relational/API_OVERVIEW.md#inspect-what-happened) |
| Capture original operation meaning under native resources | `idempotency_owned(key)` returns a funded description or `(original_builder, owned_key, WorthQueryOperationInputCaptureDenial)`. Retry capture with those returned owners, or consume them into `into_capture_refusal` before the initiating scope ends and use `retry_capture` with fresh original-branch authority; success alone moves original input, conditions, source and branch. One shared typed payload charge follows native input custody until its last owner releases it; nested caller input heaps and allocator metadata follow their existing contracts | [Capture complete original meaning](build-an-application.md#capture-complete-original-meaning) |
| Compose one complete action | `ApplicationFeatureSpec::root::<S, F>()` or `at::<S, I, F>()`, then `.action::<Binding, Delivery>()`, optional `.locality_and_change::<Scope, Shape>()`, `.correspondence::<C>()`, `.evaluated_requirement::<Rule>()`, `.external_input::<Provider>()`, and `.finish_action()` before feature completion. Each clause is once-only; delivery is explicit. `ApplicationActionReference<S, I, F, B, D>` selects complete actual installed meaning without manufacturing it. | [Build §3.2](build-an-application.md#32-attach-actions-to-features), [Feature Capsule Authoring](../workspaces/worth-query/docs/authoring/feature-capsule-authoring.md) |
| Store fixed or discovered work beyond construction | `WorthQueryFixedOperation<S, Intent, Program, Root, Action>` and `WorthQueryDiscoveredOperation<S, Intent, Program, Root, Action>` retain the authentic runtime allocation and complete installed action. Keep an independent genuine runtime handle for fresh requests on `owner.branch()`. All refusals return actual custody; runtime close refuses `RuntimeKeepaliveRetained` while operation keepalive remains. | [Owning actions](../workspaces/worth-query/docs/foundations/ordinary-application-front-door.md#retained-runtime-and-configuration-custody) |
| Observe a required output without driving its producer | Candidate `DecisionReader::output_availability(&native_producer, typed_demand)` and checked `WorthQueryComputationReader` equivalent retain the fresh source Query and native completion dependency in the same attempt; Current or positively qualified Pending, with typed refusal otherwise. The retained owner supplies native source/completion evidence and original-image retry; this route does not promise Fresh readiness after checkpoint restore | [Source-aligned availability](../workspaces/worth-query/docs/capabilities/source-aligned-output-availability.md), compiling `topology_entry/.../output_availability/collection.rs` |
| Run a mutation | Declare an exact `ApplicationActionReference` and delivery; `request.mutate(intent)…idempotency_owned(key)?.retain_operation::<Program, Action>(&runtime)`, then `operation.advance(&fresh_request)`. No-output actions use SourceOnly; fixed output actions own their required set. | [Build §5.3](build-an-application.md#53-execute-through-the-program) |
| Observe an effect-bearing released original | Explicit idempotency resolution returns `ReleasedOriginal`, preserving the original key, intent, Native meaning and release provenance. Ordinary retries refuse with `OriginalEffectReleased` before handler work; changed intent reports drift. The observation grants no receipt, adoption or delivery authority. | [Recovered custody](build-an-application.md#current-durable-home-composition-boundary) |
| Read the original receipt on an idempotent retry | Match `RecoveredCommitted` or use `recovered_receipt()`. The sealed original owner artifacts supply all recorded fields; the receipt cannot grant live output/publication authority or reconstruct the handler result. Keep typed unpublished/unresolved custody for recovery. A recovered outbox's `inbound()` reports the genuine installed contract only after matching the original durable operation definition; unavailable or changed meaning is a typed error, and the recorded row stays inspectable. This observation grants no dispatch or verifier authority. An in-process original producer recovery keeps genuine delivery and settlement custody through Bridge/readiness; recovered settlement exposes output roles and provenance without a live `application_commit_receipt()`. | [Directory Home and retries](../workspaces/worth-query/crates/worth-query-host/README.md) |
| Select history from an original recorded receipt | `request.at_original_receipt(&phase, &receipt, maximum_history_work)` admits the exact original through the current owner history; `at_recorded_commit` accepts its durable commit coordinate. Both require fresh authority and preserve typed history refusal. After a checkpoint reopen a read at that retained coordinate rebuilds the installed indexes it selects under the request's own funding, so the original data stays readable; a read of the current head never rebuilds one. | [Directory Home and retries](../workspaces/worth-query/crates/worth-query-host/README.md) |
| Inspect and discharge managed work after Directory reopen | `managed_run_obligations()` retains the original logical identity, attempts, World association, first failure and actual terminal/release. `discharge_managed_run(&phase, identity)` needs fresh advancement and either a recorded actual live resource release or the row's `cold_release`, which Home preparation records before service for work the dead process still held (`Abandoned` or `ReleaseOutstanding`, never a completion). Abandoned work remains Failed; an unrecorded live release keeps close refused. | [Managed Directory handoff](../workspaces/worth-query/docs/domain-capabilities/execution-resource-admission-and-managed-runs.md#directory-handoff) |
| Configure application compute placement | `host::runtime::ExecutionRequestPolicy::for_workers(posture, determinism, workers)` selects placement, determinism and width; start with Serial. Pass the policy through application resources. Platform stages use `ExecutionRequest::run_native`, `run_native_with_checkpoint` and `KernelContext::poll`; an operation that is one stage of its request uses `run_single_stage`, which its own nested stages join; scoped visitors use `KernelContext::work_loan` to charge the original account. Propagate typed request and allocation failures. | [One process execution service](build-an-application.md#one-process-execution-service), [Original-scoped work](../crates/worth-execution/README.md#original-scoped-work), [Single-stage operations](../crates/worth-execution/README.md#single-stage-operations) |
| Fund automatic Directory Home upkeep after application advancement | Pass `host::WorthQueryApplicationHomeCheckpointLimits::new(entries, payload_bytes).with_maintenance_allowance(work, memory_bytes)` through the Home request's `with_checkpoint_limits`. Defaults are 1 Gi work units per advancement and 256 MiB shared retained/scratch memory; no wall-clock deadline applies. The Host owns this allowance; exhaustion leaves maintenance due or pending and preserves the business result. Explicit `checkpoint` and `recover_checkpoint` use their invoking request. | [Checkpoint limits](../workspaces/worth-store/crates/worth-store-application/src/checkpoint/limits.rs), [Host checkpoint calls](../workspaces/worth-query/crates/worth-query-host/src/application_home/checkpoint.rs) |
| Share workers across applications and checkpoint reopen | Construct `ExecutionAuthority::try_construct(ExecutionAuthorityConfig::for_workers(workers))` once at process startup, retain its `Arc` above sessions, and pass clones through installation's `with_execution_authority`. A final handle drop does not authorize constructing another physical authority in that process. | [Shared service and runnable example](build-an-application.md#one-process-execution-service) |
| Configure explicit request-memory accounting | `ExecutionBudget::new(workers, memory, work)` and `SerialMemoryBudget::new(memory)` accept optional memory ceilings. `Some(bytes)` selects a finite ceiling. Retain each reservation with its payload and handle finite-capacity or counter-overflow denials. | [Explicit request-memory policy](build-an-application.md#optional-request-memory-policy) |
| Retain a result whose heap size is not known before evaluation | Original `ExecutionRequest::run_measured_result(ceiling, known_bytes, &mut reservation, kernel)` reuses Scope admission and lends `ExecutionResultMemory` on that same reservation for before-growth claims. It measures opaque callback results/errors before framework retention and leaves their actual heap charged until release. This is post-materialization admission unless the source cooperates before allocation; declared Scan/Map maxima remain separate real contracts. | [Request-memory policy](build-an-application.md#optional-request-memory-policy) |
| Check invariant interruption and configure work policy | Call `Context::check_live()` or `ScopePlanner::check_live()` and propagate `CustomInvariantInterruption::{Cancelled, DeadlineElapsed}`. Configure optional domain work through `RelationalInvariantWorkBudget::new(limit)`; supply an explicit accounted execution budget when work measurement is needed. | [Optional invariant work and original interruption](build-an-application.md#optional-invariant-work-and-original-interruption) |
| Return a typed refusal from an installed invariant | Declare the rule's `Refusal` and canonical `RefusalBinding` with a finite wire maximum. Return `Violation(refusal)` or an evaluation error `WorthQueryApplicationInvariantError::Cause(refusal)`; installation and commit retain the invariant identity and original canonical cause. The original commit denial decodes through `decode_invariant_refusal::<Binding>()` and retains exact bytes. Installed binding order determines the first violation; encoding failure and cancellation remain distinct outcomes. | [Typed invariant refusals](build-an-application.md#typed-refusal-from-installed-invariants) |
| Match Native checkpoint recovery failure | `host::primary_graph::{RelationalRecoveryStop, RecoveryFailureClass, DurabilityError}` expose the original stop from `native_recovery_cause()`, including corrupt and unsupported legacy checkpoint classes. Content, request and allocation stops also retain their original values. | [Typed causes and recovery](build-an-application.md#typed-refusal-from-installed-invariants) |
| Enforce application relation laws | Declare `.acyclic()`, `.symmetric()`, `.unique(scope)`, `.same_partition_endpoints()`, `.reaches_at_least(n, kinds)` or `.orbit()` on the registered `ApplicationRelationIntegrity`; native commit validation judges proposed edges, physical multiplicity and distinct reachable targets, including creations and removals. The stored orbit law requires homogeneous endpoints and exactly one predecessor and successor per live member. It also enables private committed aggregate identity and lineage under one Native owner; ordinary orbit/lineage inspections, tracked orbit decisions and complete declared orbit queries are available; scoped and tracked lineage reads are unavailable. Generic Native branch reconciliation retains its separate typed limitation. A native failure that blocks the current execution point prevents custom invariant preparation; administrative admission still comes first. Inspect original typed law fields through the commit denial's `relation_law()` view, including `EndpointDeletion` for an endpoint protected by live relations. Match its original `mode` and `cascade_delete_policy` through Host's `application_invariants::{EndpointDeletionIntegrityMode, CascadeDeletePolicy}`. | [Relation laws](../workspaces/worth-query/docs/modeling/relation-laws.md) |
| Read a derived endpoint set in a rule or decision | Declare `ApplicationDerivedRelation`, its typed endpoint reference and the actual operation derived-read association. Ordinary invariant factories resolve `typed_derived_relation`; preparation and evaluation use separate proposed/committed frozen proofs. Decision readers require actual issued source scopes and record physical plus empty-adjacency facts. Finite projected endpoints compose through graph laws, walks, orbits and derived component sets. `setup.derived_relation_count` binds a framework owner to an actual `ApplicationDerivedCollection`; retained counts use the disposable derived-view lifecycle and can be discarded/rebuilt. This closed count input requires an Entity root. | [Derived relation meaning and worked examples](../workspaces/worth-query/docs/domain-capabilities/canonical-graph-obligation-progression.md#derived-relation-meaning) |
| Retire an authored source and its separately produced realization publications atomically | Declare producer `OWNERSHIP = ProducerPublicationOwnership::SourceScopeCascade` at installation. Only an entity-specific source scope is eligible. The installed authored correction binding supplies the distinguished source and explicit `co_retire_created` / `co_restore_retired` roles, including zero-or-one co-anchors; each present anchor is independently authored and has its own inverse Create. Native computes the complete transitive source-scope closure and checks the exact roster. Typed partial, extra, repeated, foreign-source and corrupt-origin refusals retain affected records. `restore_retired` restores every publication atomically with separate provenance, fresh generations and the historical content referenced by its Native-owned inverse fields. Owned publications refuse independent retirement (`OwnedPublicationRequiresCascade`), and restoration without their owner (`PublicationOwnerUnavailable`). References and shared input dependencies never imply ownership; independent producers retain their existing behavior. Ordinary owned-record admission follows only the touched record's incident private custody links. It validates the reached publication and independent current route presence without expanding other members. Destruction follows business inputs one hop; authored and producer cascades use the existing transitive closure owner explicitly. Published correspondence equality compares canonical route roles; separately typed retirement-closure evidence is diagnostic admission evidence and does not change live-versus-restored receipt equality. | [Source-owned producer publications](build-an-application.md#source-owned-producer-publications), [custody contract](../plans/WORTH-query/authored-retirement-custody.md) |
| Retire an authored input while surviving producers drop their own dependent outputs | Declare `coupled_outputs` with `visitor.required::<Connection>()` on the mutation binding, using the existing `WorthQueryApplicationRequiredOutputSource` and program output connections. Derive demands from input or retained pre-image; corrections declare the same roots through `visit_coupled_outputs`. Query runs each required Preserve against the unpublished candidate; Native derives the exact owner set and refuses missing, repeated, extra or foreign participants before the single atomic commit. Closed owners are restored by Native with fresh IDs and retain their actual producer antecedents. No universal producer-input or replay contract is required. Recorded creation inverses also retire producer-owned rosters through this assembly. Aggregate paths incident to same-candidate entity retirements disappear before deferred writer cleanup; endpoints unavailable from an earlier commit still refuse. | [Source-owned producer publications](build-an-application.md#source-owned-producer-publications) |
| Compose an authored edit as one transaction | `request.edit_envelope().stage::<Root, _>(intent)` collects input-only authored stages sharing one typed key in one installed program, followed by one `.idempotency(key)` and `execute_performed(program, execution)`. A successful live envelope guarantees one Native/composite publication, genuine C authorization for every stage, ranked producer waves interleaved with later authored handlers reading their actual unpublished candidate, installed invariant and final read-support validation, all required roots in the shared ranked wave, and one receipt carrying each stage's typed result. Request-branded tokens expose results only from the envelope that issued them. The real typed envelope key is unchanged in every handler; the ordinal accessor supplies stage position. Same-key, same-intent replay is `RecoveredCommitted` after canonical identity and drift verification, both within the runtime and on a supported owner reopen. It commits nothing and does not apply effects twice. This milestone 3 contract supersedes D1637's live-receipt replay posture (D1675/D1676): no live receipt or typed stage result is reconstructed. The existing `WorthQueryRecoveredApplicationCommitReceipt` exposes `commit_reference().commit_id` (`CommitId`) and `new_product_head()` (`RecordedProductBranchReference`); match `Home` for `generation(): DurableProductReferenceGeneration` or `Memory` for `generation(): u64`. These durable coordinates support public committed-state reads and adoption. A changed or reordered envelope is typed `IdempotencyIntentDrift`; [durable receipts are #139](https://github.com/recnepspencer/worth/issues/139). Phase 8 CAD adoption consumes public committed-state reads without rebuilding platform trust. Stages write disjoint records: even different fields of a previously written record refuse `ConflictingIntent`, naming both stages and publishing nothing. The default declared-dependency mode retains installed declarations as its ordering ceiling. An installed handler may explicitly opt into pure candidate planning with `OperationHandler::supports_candidate_planning()`: Query can retain complete tracked reads and existing-record scalar/aspect effects for a stable independent authored prefix, narrow only earned peer edges, validate actual pre-stage candidate support and consume each program/result once. Whole-envelope authenticated replay/drift resolves before supplier planning. Producer edges and unsupported, opaque, creation, deletion, relation, external and nested work remain conservative; no source-ID-only independence or general producer-instance precision is promised. In that default mode, stages outside this bounded prefix can still refuse a declared-scope cycle on disjoint records. The refusal names the stages and overlapping scope. Entry and execution refusals retain the stage ordinal, binding and original typed cause; domain denials retain the original typed value and abort custody. In default dependency-DAG mode a genuine authored prefix is required; a producer-before-any-authored declaration still refuses `StageAfterProducer`. Later authored stages may consume earlier required output, and a final ordinary authored stage may compare and advance application generation/frontier fields within the same commit; its `DeclaredEditDependency` and a cycle's `DeclaredEditScopeCycle`, including `DeclaredEditStage`, `DeclaredEditParticipant`, `DeclaredEditReadScope` and `DeclaredQueryRead`, are typed payloads exported by `worth_query_host::facade::application_entry`; the refusal does not invent an empty transaction or a synthetic prefix. Snapshot consistency, dependency support, authorization and atomic publication are public guarantees; a kernel consumer does not reconstruct or revalidate them after success. Later concurrent edits are separate transactions. | [Edit-envelope plan](../plans/WORTH-query/p5-s6-plan.md), [Resolved-instance dependency contract](https://github.com/recnepspencer/worth/issues/141), [Cold Query installation hook remains open](https://github.com/recnepspencer/worth/issues/142) |
| Append an actual runtime cohort or recorded correction | `runtime_stages(&program).push_stage::<Root, _>(intent)` retains nominal typed bindings and original branded ordinals in the same execution spine. Selecting `edit_envelope().ordered()` before keying binds positioned semantics and the whole original order under the same key; original C authority, genuine pre-stage D reads, one handler execution, real producer barriers, final support, same-record conflicts and one commit remain. Its first position may read current C despite installed potential-writer overlap: no future root or producer is run before it, unavailable future inputs refuse their real reads, and later invalidation still refuses final support. The existing corrective/reapplication request supplies `edit_envelope::<Correction, Program, Root>` before any inverse handler or publication; canonical whole-key replay/drift runs first, and only its actual root contributes inverse material. The current Native source grammar retains Edit's prefix-first consumed sources, or a genuine Retirement/Restoration prefix plus its consumed later sources, including repetitions and zero later stages. Later stages always run inside the one coupled assembly, also when a restoration has no recorded coupled group. After a Retirement/Restoration prefix, a later edit stage owes its source's current owners what a lone edit does: each may republish from its exact predecessor (recorded Required, as before) and none must; the prefix's linked owners stay required. Historical validation retains exact required owners, participant restrictions and predecessors, and accepts older records that list a later owner as required. Only the prefix retires: a later stage that deletes the live owner of a source-scope output the prefix does not retire refuses `LaterStageRetirementPostponed { issue: 369, stage, owner }` before publication (public #369). Only the current artifact version is supported; recreate development artifacts instead of migrating them. | [Runtime cohorts](build-an-application.md#runtime-cohorts-and-positioned-authored-execution) |
| Append an authored action without a required graph | Use `ApplicationNoOutputGraph` in static `stage`, Runtime `push_stage`, or corrective/reapplication `edit_envelope`. The ordinary installed action retains whole intent, nominal admission, real read/producer barriers, typed Native effects and one commit; an installed required-output source cannot opt out. No object or geometry producer is invented for final document edits or genuine last-object retirement. | [Authored stages without required outputs](build-an-application.md#authored-envelope-stages-without-required-outputs) |
| Assign a typed key or admission limits to one authored stage | `stage_with_key` and `push_stage_with_key` accept the binding’s own key type through `WorthQueryExplicitEditStageKey` or derive it from the aggregate key and authored position through `WorthQueryDerivedEditStageKey`. `WorthQueryEditStageControls` carries typed preconditions and producer round limits. The aggregate key owns the durable outcome. Each typed stage key contributes to the complete intent. Execution and resolution open on the caller’s `ExecutionRequest`. Live values are read through the typed token returned by append or `last_stage_token()`. | [Edit envelopes](build-an-application.md#runtime-cohorts-and-positioned-authored-execution) |
| Confirm a runtime-envelope key without executing it | Rebuild the original nominal typed stage inputs, key and mode, then consume `runtime.resolve_idempotency(execution)`. The shared aggregate owner checks the complete canonical intent and every real admission. `Unseen` returns before supplier planning, handlers, producers or publication; it does not confirm a cached answer. Recorded resolution retains the authentic original receipt, drift/released/pending meanings and no reconstructed stage results. A pending publication that needs recovery remains typed unavailable with custody intact; resolution does not resume or settle it. Normal execute retains its recovery path. Cached original request DATA is not authority, and a later editor default/frontier must not replace it. | [Runtime cohorts](build-an-application.md#runtime-cohorts-and-positioned-authored-execution) |
| Acquire actual repeated-family prerequisites | `ApplicationOutputOccurrences<Component>` names one complete component (`ApplicationOccurrenceComponent<S>`, whose type is its identity) and composes its finite typed groups recursively with `ApplicationOccurrenceGroup<Left, Right>` (including repeated exact-component placements inside nested static continuations, expanded once for declaration while retaining every runtime selector) and uses the existing output wave with complete SDK-drained typed prerequisite relations (including sealed `(outer, (middle, leaf))` paths over existing nested result slots), genuine source-generation/binding/parameter partitions and all Prepared/Verified parents before dependent execution. Declare mixed row partitions with `relation_where_absent(relation, nested, field)` and existing `relation_where_equal`; excluded candidates retain full predicate support, and every selected row maps to its genuine typed Parent. Unavailable or denied data is not absence. Static continuations inside a component retain their selectors and runnable precedence; both the full static graph and its inter-component projection must be acyclic. Actual prerequisite readiness still precedes scheduling priority. At an authored barrier, only needed occurrences and their transitive parents capture incoming queries; pending consumers wait, while identity coalescing and alias static selectors remain eager. Captured incoming support stays strict. Before leaving each wave, Query re-closes component outgoing discovery against the actual candidate and drains newly linked consumers without supplier replay. Only outgoing closure observations are replaced by that complete funded read; final validation, consumed incoming/verified-output/numerical support and static selectors stay strict. Actual cycles, missing/future inputs and late consumed-support changes cannot authorize effects. | [Repeated-family outputs](build-an-application.md#repeated-family-required-outputs) |
| Prepare genuine producer inputs before their required parents | Declare `ApplicationCapturedInputConnection<Base, Capture>` in one complete nominal component and a matching `WorthQueryProducerInputCaptureContract`; configure the original handler with `producer_with_input_capture`. Its readonly `capture_inputs` returns charged owned data plus every read-issued source and typed parent demand on fixed ports. Query drains the actual set, revalidates unconsumed captures before suppliers, replaces superseded incoming planning without creating orphan roots, and consumes the original data once through `prepare_captured_decision` with fresh D targets. Native-ready outputs use normal readiness; original captured read authority and final support remain strict, including ordinary input cutoff and replay. | [Captured producer inputs](build-an-application.md#capture-producer-inputs-before-preparing-required-parents) |
| Edit an authored source with source-owned outputs atomically | Declare the finite roots through `coupled_outputs`. Their Initials or Preserves read the unpublished edited source and publish with it in one Native commit and receipt. Native selects a current predecessor or admits genuine route absence. Sources created by the edit or an earlier producer are validated at that exact applied candidate using Native allocation evidence; all permissions stay at C and applied descriptions never become current scopes. Producer or custody refusal leaves the model unchanged; same-key retry returns canonically recovered original meaning without a new effect. Current demands and same-build cold reopen reuse the outputs without readiness commits. Fixed required trees prepare their roots and computed descendants in the same candidate; discovery reads the actual applied parent with C authority, and its complete support is checked against the final candidate. Demand-only graphs remain lazy. Declared occurrence order prepares all parents before shared children, including unequal paths. Automatic demands coalesce only an actual full-generation source/family/partition route; explicit duplicate writers still refuse. The immutable order index is retained by validated/installed program meaning, with charged point lookups in an edit. Automatic fixed-tree demands verify healthy families against the exact candidate without opening their producers, including by rejoining an original committed Ready. Ready never exempts source/output facts or the current build from verification; a publication without Ready cannot grant that result reuse. Final qualification refuses a later contribution that invalidates verified parent support. A fresh generic selected-program entry without its required source preparation refuses `RequiredOutputPreparationMissing` with the binding identity; receipt replay and intent drift precede this fresh-entry refusal. Independent families use their current canonical Native route, with the same atomic source/publication receipt and readiness reuse. Retirement and restoration retain their source-owned restrictions. Fixed and discovered roots both join typed Runtime/static/corrective envelopes. A discovered source retains its recipe and computes zero or real demands only after its actual authored position; NoGraph cannot omit that installed source. Current full intent binds discovered posture, and inverse/reapplication bind exact kind/root as well as input/ancestry. Discovered required roots compute their demands from the authored candidate under C authorization and join the same wave; their query support is retained through final qualification. Root and dependent connection refusals preserve their typed original cause as `DiscoveryConnection`. Delivery of a co-committed output hands back the performing writer's original receipt with its readiness delivery and producer explanation, without another producer contact or commit; later current demands in the same runtime rejoin that delivery and keep the receipt. Checkpoint-reopened current demands reuse healthy publications without producer contacts, live producer receipts or commits. Advancement may report runnable `Progressed`, or `Pending` while the readiness delivery is outstanding, before `Settled`. `recover_discovered_required_outputs` requires the actual original receipt and still-active original source custody: acquire recovery while the original handle is incomplete. Settlement closes that source, and the receipt alone cannot reopen it (`RetainedBasisUnavailable` after source handles release). An actual performing writer superseded within its own candidate retains its original Live delivery for the real successor; that custody does not grant Current or Stable, and canonical replay remains `RecoveredCommitted`. General demand continuations remain separate in P5/S6; the explicit edit envelope supports an ordinary final generation/frontier stage. Declared predecessor observations retain each coupled writer's actual pre-append inputs and use the held current-C read control. A later append that changes an earlier read is qualified: touch-marked derivations are compared exactly before use, and a changed one re-derives (a fresh part for a verified parent, a successor round that supersedes its chain's earlier round for a published producer (Native retracts the chain's earlier effects to the image before its first round and applies the round as written; kept keys keep their identities, dropped records are never published), otherwise a #119 postponement: `PriorEffectRead` for a read of its own chain's other writes, a relation read, by field or by endpoint, that reaches a record its chain created (#277), or a round naming a record only a superseded round created; `IntervenedOutput` when another member changed a record the chain or the round changes after the chain's first round; `RetiredReference` when another member still names a record the round no longer creates), equal consumers settle, task-owned discovery selects again (`SupersededSelectionDropped` for a dropped child, a dropped parent that derived, or any derived output no live selection reaches at the end of the edit), a root selection never re-runs and its support holds through its own stage until the next authored stage's append by owed order, and domain refusals wait on their proofs. A comparison unavailable at an intermediate image keeps the derivation for final support to decide; any other comparison failure refuses at once. Final support checks a reopened read up to its invalidator and every other read in full; what still differs refuses plainly with `CoupledReadSupportChanged`. No refusal is held for an open issue. | [Ordinary coupled source edits](build-an-application.md#ordinary-coupled-source-edits), [P5/S6 plan](../plans/WORTH-query/synchronous-edit-publication.md) |
| Bound synchronous producer starts within an edit | Set `producer_round_limits(ApplicationProducerRoundLimits::new(per_route, per_attempt))` on the mutation or owning operation builder. Positive finite bounds default to 64 starts per exact source/family/partition route and 4,096 across the attempt. Verification executions and symbol retries count; read-only certification does not. The next over-bound start refuses typed before producer contact, and the complete edit remains unpublished. Replaying a committed idempotency key consults its original receipt before producer execution. Resource ceilings grant no authority and are separate from output-demand settlement-attempt controls. | [Synchronous source edits](build-an-application.md#source-owned-producer-publications) |
| Retire and restore generated records with Native aggregate memberships | The same authored cascade and coupled Preserve paths derive private membership deletion and recreation through the existing Native aggregate consequence owner. Applications supply application-visible edge changes and never submit Native-private membership records. | [Source-owned producer publications](build-an-application.md#source-owned-producer-publications) |
| Reverse an authored relation splice | Add typed `DeclaredPreImageRelationLocus::from_relation(relation)` entries with `DeclaredPreImageDemand::with_relations`, or use `relations_only`. Read the original endpoints through the operation's declared reads; a link born with an endpoint the same operation creates needs no read, because its absent prior endpoints are structural. A `relations_only` creation inverse reads optional co-born output presence through `output_entity`. Correction material exposes authenticated empty loci and each before/after endpoint pair; `resolve_historical_entity` reacquires only live, correctly typed endpoints. Native-derived inverse admission requires exact replacement removal and prior endpoints, remapping only admitted fresh authored anchors. Unsupported audit visibility refuses before effect. Inspect `relation_preimage_failure()` for the typed cause and `affected_records`. | [Source-owned producer publications](build-an-application.md#source-owned-producer-publications) |
| Read a source-owned producer's own predecessor orbit without self-invalidating | A tracked orbit whose aggregate and complete walk are wholly covered by the admitted producer predecessor become actual committed output postconditions on succession. Whole retired footprints retain genuine Native retirement postconditions after every observed entity is proven predecessor-owned and its retirement is compared through candidate completion; partial and foreign footprints keep ordinary support. Exactly one publication follows a real source edit; later source or foreign-publication changes remain observed. No new reader, producer-input constructor or durable replay input is required. | [Source-owned producer publications](build-an-application.md#source-owned-producer-publications) |
| Retain borrowed required-output consumers through retirement | The sealed synchronous prerequisite wave retains actual current or same-candidate Native publication custody. Native keeps the consumed routes and separate current input incidence with the consumer, selects surviving consumers transitively, and requires the exact successor roster atomically. Borrowed cells remain owned by their original publisher; no synthetic owned edge, application writer-enrollment hook or currentness stamp is needed. Read-only current parents remain reads; absent fresh-writer routes still refuse. | [Source-owned producer publications](build-an-application.md#source-owned-producer-publications), [current ownership contract](../plans/WORTH-query/authored-retirement-current-ownership.md) |
| Refuse non-custodial destruction of owned publication records | Native commit admission refuses Delete/Unlink and endpoint retargeting of current opted-in members and owned edges, even without output roles. Authenticated Native-private current records retain route, publication and generation through checkpoint and document checkout. Only that route's authentic current succession or an admitted covering cascade discharges custody. `OwnedPublicationRequiresCascade` preserves the current publication, exact record and owner; contradictory roster facts refuse `CorruptCurrentOwnership`. Applications cannot write the roster or the independently maintained route-presence records. Current reads follow touched-record adjacency: field-only writes select member and edge claims; destructive and route-lifecycle edits also select the source’s scope and position links. Parameterized sources remain eligible, with work charged to their own current route degree. Reached publications authenticate their own current route pairing. Cold load compares the two private current facts for the loaded region without historical envelopes. | [Source-owned producer publications](build-an-application.md#source-owned-producer-publications), [current ownership contract](../plans/WORTH-query/authored-retirement-current-ownership.md) |
| Shrink a producer-generated tree whose children own their publications | The existing SourceScopeCascade declaration also governs producer succession. Native verifies deleted predecessor members as anchors, reuses its recorded source-scope closure, and requires the exact complete retirement in the same commit. Each route keeps its original provenance. Regrowth and demand following recorded size-edit undo create fresh generations/publications; redo uses the existing reapplication contract. Demand `authored_retirement_error()` borrows the typed Native cause and affected records. `ExtraCoupledOwner` detail identifies the actual requested route and failed catalog site without changing owner admission. `root_settlement().outputs_of::<Contract>()` contains canonical roles; `closure_evidence_of::<Contract>().family_entries::<Family>()` separately exposes admission-only descendant Retire witnesses. | [Source-owned producer publications](build-an-application.md#source-owned-producer-publications), [succession contract](../plans/WORTH-query/producer-succession-cascade.md) |
| Read an owned producer's predecessor inputs | Declare `PREDECESSOR_READS` with typed read-only operation references, then call `DecisionReader::predecessor_observation(operation, closure)`. The existing authorization owner independently admits the read operation at C using the producer's current principal/original source scope. Native selects the exact succession predecessor, including the actual pre-append applied input image of a coupled writer without claiming it was a committed basis. Historical read handles cannot mint mutation targets; old keys stay outside current dependencies, while C permission support remains current. First/cold reads refuse `PredecessorBasisUnavailable`; undeclared/mismatched reads refuse typed. Restored publication origins refuse `PredecessorBasisUnavailableForOrigin` pending #94. Fresh connected producer inspection exposes `predecessor_reads()` as borrowed original coordinates, operation and historical keys; this grants no current dependency or old-root custody, and unavailable metadata remains `None`. No durable format change. | [Predecessor input reads](build-an-application.md#declared-predecessor-reads) |
| Return a typed domain denial from an output producer | Declare the provider's `type DenialValue` as a canonical binding of the operation's `Denial` with a finite wire maximum, as `WorthQueryProjectedProducerDenial<P>` projecting each denial onto such a binding or an explicit absence, or as `WorthQueryUndeclaredProducerDenial`. Installation refuses an unbounded binding. A `ProducerDomainDenied` demand denial decodes through `decode_producer_denial::<Binding>()` and keeps exact bytes in diagnostic clones. Mismatched, undeclared and unencodable values are refused by type. `domain_reason()` stays diagnostic text. | [Typed producer domain denial](build-an-application.md#typed-producer-domain-denial) |
| Require an invariant of every producer publication | Declare `REQUIRED_INVARIANTS` on the producer binding. Each publication is admitted only when the rule passes or Relational proves the candidate's footprint touches no kind in the rule's declared closure; the receipt's `non_applicability()` is then `CandidateOutsideClosure`. A scoped-out rule (`NoApplicableTouch`, as for a raw delete), refused preparation, or a candidate with no intents (no receipt) refuses the publication, and the demand denial's `producer_requirement_denial()` names the receipt's verdict and basis. | [How it works §9.8](how-it-works.md#98-publication-live-reads-and-output-demand) |
| Observe reads by an installed invariant | `host::application_invariants::WorthQueryInvariantProjectionWork` describes reads. `ScopePlanner::reads()` observes preparation; `Context::reads()` includes preparation plus this evaluation, across every proposed and committed view. Counts describe Query reads and grant no access. | [Invariant reads and observations](../workspaces/worth-query/docs/foundations/invariants-and-read-observations.md) |
| Follow an invariant entity between the two views of one proposal | `target.reobserve_entity(&entity_binding, &issued_selector)` freshly observes the same physical entity under the target view's declared kind, original controls and prepared scope. The selector must belong to the same actual proposal and installation; it grants no read authority. A removed target returns `None`, while stale/foreign selectors or undeclared access refuse. The returned handle has the target posture; ordinary cross-view reads remain refused. | [Invariant views](../workspaces/worth-query/docs/foundations/invariants-and-read-observations.md) |
| Read persistent names inside an installed invariant | `view.name_of(&entity)` and `view.birth_of(&held)` on the proposed or committed view, in preparation and evaluation; decode with `RecordedNameBirth::decode_discriminator::<D>()`. `committed()` reads names at the proposal's basis only; `proposed()` adds the names the commit itself mints, keeps and ends, exactly as Relational finalization records them. A refused naming plan refuses the commit with its exact `LineageNameDenial`. Refusals are typed `WorthQueryInvariantNameDenial`. | [Holding and resolving names](build-an-application.md#holding-and-resolving-names) |
| Read complete reachability inside an installed invariant | `view.walk(&binding, RelationDirection::Forward, &root)`, `closure(.., &roots)` and `reaches(.., &from, &to)` consume one installed endorelation. Native-backed results retain the original payer and every visited entity/physical edge enters prepared admission. Cancellation and resource refusal return typed errors. | [Invariant walks](../workspaces/worth-query/docs/foundations/invariant-walks.md) |
| Read a persistent orbit inside an installed invariant | Use `view.orbit(&relation_binding, &member)` on the proposed or committed view. `members()` is successor order from the current anchor, `identity()` is the persistent typed name, and `len()` is the orbit size. `orbit_of(..)` preserves the same complete entity/edge footprint. Both calls obey installed binding, view affinity, declared access and prepared scope; a cyclic relation without the declared orbit law refuses. | [Orbit law and invariant reads](../workspaces/worth-query/docs/modeling/relation-laws.md) |
| Inspect a persistent orbit at a selected snapshot | Projection and raw operation readers expose `reader.orbit(Relation::reference(), &member)` and `orbit_of(..)`. The complete owned result exposes successor-ordered `members()`, physical `relations()`, `member(index)`, persistent `identity()` and `len()`. Operation readers require the relation's `OperationReads` permission; all members enter the original realized scope. These inspection reads record no publication decision dependencies. A retained identity grants no read, write or history-disclosure authority. | [Ordinary orbit inspection](../workspaces/worth-query/docs/modeling/relation-laws.md) |
| Narrow or page entities on one Native pin | Execute a `RelationalQueryPlan` through `worth_relational::facade::runtime` on the committed or applied pin that supplied the candidates. Semi-joins, anti-joins and sliced Foundation filters return exact observed field and adjacency revisions even when they reject a candidate. Declared ASC/DESC keys end in the canonical entity ID. Keyset windowing retains at most the requested width in ordering keys and reports whether another row exists. A consumer with disclosure rules admits all observable influence before invoking the plan. | [Pinned collection executor](../crates/worth-relational-publication/src/visibility/materialization/read_records/reader/query_plan_execution/collection.rs) |
| Acquire Native aggregate membership and its read witnesses | Call `RelationalPinnedRead::read_aggregate` or `read_projected_aggregate` with `PinnedAggregateReadScope::with_options`. The single selected-cohort traversal can retain canonical successor edges and exact live entity and kind-specific adjacency revisions, including empty adjacency and coupled-chain pins. The result retains its original request funding. | [Native aggregate reads](../crates/worth-relational/API_OVERVIEW.md#persistent-aggregate-identity) |
| Track an orbit as a mutation or computation decision | `DecisionReader::orbit` / `orbit_of` and computation readers retain original Native aggregate identity/membership and complete successor-walk facts. Lower-level admitted operation readers expose `decision_orbit` / `decision_orbit_of`. Both original bodies are sealed under the actual admission, contracts and realized scope. Fresh comparison detects identity or topology changes; retained aggregate inputs currently require full verification and a fresh computation. Live bodies have no checkpoint reconstruction door. | [Tracked orbit reads](../workspaces/worth-query/docs/modeling/relation-laws.md) |
| Query one complete persistent orbit | Add a typed `ApplicationQueryOrbitRef` with `.orbit(slot)` to a `Many` query whose root and scope are the same kind. `result.orbit(slot)` exposes identity, full length and borrowed member rows in Native anchor-forward order, including after disclosed/output-demand conversion. Governed queries require one exact `orbit_by` metadata rule in addition to member-field rules; omission refuses before Native group selection. Filters, root-path unions, explicit ordering, continuation and live lanes are refused. | [Declared orbit queries](../workspaces/worth-query/docs/modeling/relation-laws.md) |
| Inspect aggregate lineage under privileged snapshot authority | `reader.lineage(Relation::reference(), &name)` on an installation-owned projection reader acquires real stored incident history and merge-only latest resolution at its exact snapshot; the operation inspection wrapper also requires `OperationReads`. The owned result retains actual Native values and typed related names. A retained name selects the read but grants no history disclosure, member scope or decision/publication authority. An absent name refuses; a retired terminal with no successor succeeds with `latest_identity() == None`. This API does not support scoped/governed lineage, tracked lineage decisions or restoring portable names into a fresh installation. | [Lineage inspection](../workspaces/worth-query/docs/modeling/relation-laws.md) |
| Match related edges by a payload field | Mark a relation payload column `.equality_queryable(true)`. Add `where_relation_field_equal(field, parameter)` or `where_relation_field_equal_value(field, literal)` to an `ApplicationQueryRelatedPredicate` used with `where_related_exists` or `where_no_related`. One payload equality is supported per related clause. Governed queries authorize both the relation and the field for their observable influence. | Committed reads require and seek the pinned generation. Applied reads use exact adjacency. The observed source retains membership and exact field revisions, including an empty bucket. |
| Read a relation-owned payload | Add `.relation_field(selector)` to the nested result shape and read it with `row.field(selector)`. A decision handler reads a previously resolved edge with `reader.relation_field(&edge, column)`. | Both paths read the exact edge on the selected basis and retain its field revision. Governed query projection requires disclosure for the payload slot. |
| Read bounded reachability in a projection or handler | Call `reader.bounded_relation_walk(relation, direction, &root, limits)` with `host::application_invariants::WorthQueryRelationWalkLimits`. Count the root toward the node limit and count its distance as zero. | Complete results preserve the existing walk order and source witnesses. `WalkBoundExhausted(Depth | Nodes)` means the traversal exceeded the supplied bound. An exhausted decision read prevents publication. |
| Read complete reachability in a snapshot projection | In an invariant projection callback, call `reader.walk(Relation::reference(), direction, &root)`, `closure(.., &roots)` or `reaches(.., &from, &to)` with one endorelation and locally resolved identities. One pinned Native traversal retains result funding; the snapshot separately retains its reached scope. `reader.work()` reports actual reads so far. | [Invariant walks](../workspaces/worth-query/docs/foundations/invariant-walks.md#snapshot-projections) |
| Inspect complete reachability in a raw operation projection | The raw operation reader accepts `walk`, `closure` and `reaches` for a relation implementing `OperationReads<Operation>`, using the selected snapshot and installed work budget. These inspection calls do not record publication dependencies. | [Raw operation projections](../workspaces/worth-query/docs/foundations/invariant-walks.md#raw-operation-projections) |
| Record complete reachability as an operation decision dependency | Handler and computation readers accept `walk`, `closure` and `reaches`; the raw operation reader uses their `decision_*` forms. Original issued Native values pass through sealing and complete current-snapshot comparison. Structural computation inputs currently force a fresh run; live carried-value and checkpoint reuse remain unsupported. | [Recorded decision walks](../workspaces/worth-query/docs/foundations/invariant-walks.md#recorded-decision-walks) |
| Probe a managed index from a partitioned computation | In `partitions`, `partition_key` or `gather`, call `reader.index_query::<ParentBinding>(intent)` on the lent `WorthQueryComputationReader`. It is the handler's own `DecisionReader::index_query` decision read: declare the Parent with `operation_managed_index_read` and its projected fields as operation reads; the intent resolves to the operation's scope or a declared shared-owner peer, with fresh Source READ, principal and provider checks. The read's complete Source condition is recorded with the owner call that made it. A later computation run makes a fresh managed Source call before reusing a result dependent on that read. Refusals arrive as `WorthQueryComputationReadDenial::ManagedIndex(WorthQueryComputationManagedIndexDenial)`; `kind()`, `decision_plan_denial()`, `managed_index_denial()` and `native_decision_refusal()` keep the original typed cause, including cancellation, deadline and work stops. A coupled computation reads the applied candidate through its issuing assembly (see the next rows). An applied reader without that assembly refuses as `ContextUnavailable`. Never replace the probe with a cold relation sweep. | [Consumer court](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/managed_index/maintained/court/computation_read.rs) |
| Probe a managed index from a producer's coupled decision | `DecisionReader::index_query` and `WorthQueryComputationReader::index_query` can probe the exact applied candidate while the issuing coupled assembly is live. When Native proves the probed scope, its Source and the Parent reads are unchanged, the probe reuses the admitted before basis. Otherwise it builds a temporary index over the applied Source, including inherited and newly written rows of a new ordered-events scope and edits already applied at a declared peer scope. Parent projection also reads that candidate. The scope key resolves on the candidate, so a scope retired or replaced earlier in the envelope is never read as it was. The temporary index has no publication authority. The Source and projection support are recorded with the decision or computation call; a before-basis read is refused (`CoupledReadSupportChanged`) or derived again when a later member changes what it read, and a derived-again round's probe of its own chain's record refuses (`PriorEffectRead`). Cancellation, deadlines and work stops keep their typed causes. | [Consumer court](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/managed_index/maintained/court/producer_read.rs) |
| Probe a managed index at a peer scope | Declare `operation_shared_owner_managed_index_read::<ParentBinding, _, _, _, _, _>(op, Relation::reference())` beside `operation_managed_index_read`. A peer is a scope sharing an owner with the operation's scope through the relation (`owner -> own scope`, `owner -> peer`); installation requires an input-named Parent whose scope entity is the relation's `to` endpoint, and a shared decision-read scope cannot lend it (declaration and archive refusal). Several governing relations may be declared; any of them admits a peer. Both owner sets are recorded adjacency facts and every probed scope records its own Source fact, so relation or peer Source edits invalidate the decision. Any other scope, foreign principal or undeclared peer refuses as `ForeignAssociation` before any provider call. | [Installation court](../workspaces/worth-query/crates/worth-query-court-installation/tests/worth_query_court_installation/installation/managed_index_parent_profiles/shared_owner_read.rs), [Operation court](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/managed_index/maintained/court/peer_operation.rs), [Consumer court](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/managed_index/maintained/court/producer_read.rs) |
| Filter an application query by a parameterized expression | Build `ApplicationQueryWhereFilterOperands::new().field(name, field)?.parameter(name, parameter)?.parse(source)?` (or `.admit(&draft)`) and attach it with `.where_filter(filter)`. Operands are root-entity fields (optional fields are `Option` operands), declared typed parameters (required or optional), and authored `.literal(name, encoded)` scalar constants; the program is one Foundation Bool expression admitted statically (unknown names, non-Bool results, type mismatches, unused operands, invalid literals and unit-bearing values refuse before installation; undeclared parameters, optionality mismatches and foreign fields refuse at schema declaration). `where_equal`, `where_equal_value` and root paths remain the index-seeking selection; root-entity `where_equal` and `where_equal_value` also narrow a root-path union. The filter narrows the selected candidates before ordering and result limits, charges each evaluation slice to the request budget, stops at cancellation/deadline safe points, and records every examined candidate's filter fields as set evidence, so a filter-only edit stales prior sources. Current bounds: exact-root and root-path selections; operands are the root entity's own fields; Decimal operands wait for a schema Decimal binding and unit-bearing (Quantity) operands for a unit-to-dimension contract; managed-index Sources refuse filters. | [Read composition](../workspaces/worth-query/docs/authoring/read-composition.md#residual-where-filters), [court](../workspaces/worth-query/crates/worth-query-court-decl-host-where-filter/tests/worth_query_court_decl_host_where_filter/where_filter/mod.rs) |
| Use one query for filters that may be absent | Create an optional `ApplicationQueryParameterRef` with `::optional(name)`, declare it with `.parameter(reference)`, and bind a typed `Option<T>` with `.bind_optional(reference, value)`. The where expression receives an `Option` operand and can short-circuit with `!is_some(limit) || ...`. Structured `where_equal` lookups and managed-index probes require a non-optional parameter. | [Read composition](../workspaces/worth-query/docs/authoring/read-composition.md#residual-where-filters), [Optional Date & Text court](../workspaces/worth-query/crates/worth-query-court-decl-host-where-filter/tests/worth_query_court_decl_host_where_filter/where_filter/ranges.rs) |
| Filter a query field against a fixed authored constant without runtime parameters | Call `.where_equal_value(field, ApplicationEncodedScalarValue::try_new(value)?)` on `ApplicationQueryDefinitionBuilder` for structured equality on an equality-queryable root field, or `.literal(name, encoded)` on `ApplicationQueryWhereFilterOperands` for residual expression comparisons against typed scalar constants (including `CanonicalDate` and custom scalar bindings). Literal values round-trip through the package archive, join canonical graph/planning identity, and require exact scalar-family matching. | [Read composition](../workspaces/worth-query/docs/authoring/read-composition.md#residual-where-filters), [Literal & optional court](../workspaces/worth-query/crates/worth-query-court-decl-host-where-filter/tests/worth_query_court_decl_host_where_filter/where_filter/optional_and_literals.rs) |
| Narrow a query by absence or existence of related records (`NOT EXISTS` / `EXISTS`) | Build `ApplicationQueryRelatedPredicate::forward(relation)` or `::reverse(relation)` with optional target `.where_equal(field, param)`, `.where_equal_value(field, encoded)`, and `.where_filter(filter)` clauses, and attach it with `.where_no_related(...)` or `.where_related_exists(...)` on `ApplicationQueryDefinitionBuilder`. Governed queries authorize the internal relation via `ApplicationQueryDisclosureContract::use_relation_by(...)` and target fields via `.use_field_by(...)` (checked fail-closed before touching any rows or edges). Admission derives required forward/reverse adjacency automatically; execution meters frontier/edge scans, memoized target checks, and work/memory budgets, and records examined adjacency revisions plus inspected target fields into the observed source footprint so root, edge, or blocker-field mutations invalidate prior sources with zero stale reads. Current bounds: exact-root and root-path selections (orbit, component, managed-index, and continuation shapes refuse). Formally checked in [`specs/tla/related_absence/RelatedAbsence.tla`](../specs/tla/related_absence/RelatedAbsence.tla) and validated by a 64-seed differential graph DST. | [Read composition](../workspaces/worth-query/docs/authoring/read-composition.md#related-record-absence-and-existence-predicates), [Related-absence court](../workspaces/worth-query/crates/worth-query-court-decl-host-where-filter/tests/worth_query_court_decl_host_where_filter/related_absence/mod.rs) |
| Subscribe to live whole-result updates preserving negative and related-record invalidation evidence | Declare `.lanes(ApplicationQueryLaneEligibility::one_shot().with_live()).live_whole_result()` on `ApplicationQueryDefinitionBuilder` (compatible with `where_filter`, optional parameters, literal constants, and `where_no_related` / `where_related_exists`) and subscribe through `request.query(intent).subscribe_whole_result(limits)` (or `subscribe_whole_result_governed(...)` / `subscribe_whole_result_approved(...)` and `*_in_advancement` variants). Returns `WorthQueryApplicationWholeResultLiveSubscription` exposing `initial()` / `take_initial()`, `next(&fresh_request)` / `next_in_advancement(&phase, &fresh_request)`, and `close()`. Captures the complete metered invalidation footprint across `result_set_observation` (negative filter candidates, related adjacencies, examined blocker fields) and returned-row `observed_sources`, re-admits principal and capability authority against current branch truth before every poll/delivery (failing closed on revoked grants/principals with zero leaked rows), and skips unrelated-project or unexamined-aspect commits with `Pending`. Queries without `.live_whole_result()` keep exact prior canonical identity and archive bytes. Current bounds: exact-root and root-path selections (`live_cause`, orbit, component, managed-index, and continuation refuse). Formally checked in [`specs/tla/live_subscriptions/LiveSubscriptions.tla`](../specs/tla/live_subscriptions/LiveSubscriptions.tla) and validated by a 64-seed differential live-subscription DST including Directory Home reopen. | [Read composition](../workspaces/worth-query/docs/authoring/read-composition.md#whole-result-live-subscriptions), [Whole-result live court](../workspaces/worth-query/crates/worth-query-court-decl-host-where-filter/tests/worth_query_court_decl_host_where_filter/live_whole_result/mod.rs) |
| Configure live delivery and wait for changes | Use `WorthQueryApplicationLiveControls::with_delivery`, `WorthQueryApplicationLiveLimits::with_delivery`, or `session.with_live_delivery` to select `KeepLatest` or `BoundedBatch` and a Bridge backpressure posture. Attach a `BridgeLiveSubscriptionWake` with `with_wake` or `session.with_live_wake`. Capture its generation before reading, then await `changed_since` after a pending read. Wakes carry no row or authorization evidence. Deliveries still require a fresh request. Query reports lossy backpressure as terminal overflow and exposes `acknowledged_resume_basis()` for reconciliation from the last processed Native patch. `session.watch(...)` uses the same delivery settings, wake, and resume coordinate. Its KeepLatest watch retains the most recent matching notification and re-admits before refreshing the full Parent. An expired session proof withholds rows until renewed admission, and confirmed revocation closes the watch. | [Read composition](../workspaces/worth-query/docs/authoring/read-composition.md#whole-result-live-subscriptions) |
| Select complete reachability in a declared query | Compose `ApplicationQueryRootPath::forward_closure` or `reverse_closure` over an endorelation with ordinary hops and guards. Original Native complete bodies support row/set currentness; `receipt().root_path_steps()` reports actual per-step reads. | [Declared query closure](../workspaces/worth-query/docs/foundations/declared-query-closure.md) |
| Observe reads by a declared query | On an ordinary application result, use `result.receipt().inspect().read_work().reads()`; the lower Host query receipt exposes `receipt.reads()`. `WorthQueryInvariantProjectionWork` reports actual field, adjacency, endpoint and index reads separately from projection capacity and authorization work. These are Query boundary observations, not total CPU, heap or storage I/O. Reused computation facts add no historical reads; fallback preserves reads already performed. | [Read observations](../workspaces/worth-query/docs/foundations/invariants-and-read-observations.md#inspection-and-debugging) |
| Declare source inspection for an authored operation | Implement `ApplicationSourceDisclosureBinding<Schema>` and add `inspection_disclosure Binding,` to its mutation binding. Declare who may inspect the operation separately from who may correct it. | [Source contracts](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#prepare-the-inspection-contracts) |
| Keep an original query for later explanation | Clone `result.receipt().inspect().observation()` before dropping the result. Inspect it with its original binding; each fresh inspection checks current permission. | [Keep originals](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#keep-the-evidence-you-will-inspect) |
| Preserve a settled producer when reading its output | Query through `request.at(settlement.observation()).query(...)`. Save the original query observation before closing the result. Keep the earlier authored source receipt separately; a plain head query does not infer a supplier. | [Read settled output](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#original-settled-producer-custody) |
| Diagnose a missing retained verification fact | Match `host::primary_graph::WorthQueryOutputDemandDenialKind::RetainedVerificationFactUnavailable(reason)` to distinguish native revision and exact indexed-selection denial categories when retained verification metadata names no retained fact. The actual currentness reader refuses before accepting a clean mark; internal fact positions are not public identities. | [Retained cause courts](../plans/WORTH-query/execution-retained-causes.md) |
| Close an admitted graph plan after operation custody transfer | `WorthQueryAdmittedGraphWorkPlan::release()` returns a release receipt only while the plan retains capacity. Handle `host::admission::graph_obligation::WorthQueryGraphWorkReleaseDenial::OperationCapacityTransferred` when operation execution already owns the reservation. The descriptive refusal grants no capacity or release receipt. | [Retained cause courts](../plans/WORTH-query/execution-retained-causes.md) |
| Diagnose retained settlement provenance | Match `host::primary_graph::WorthQueryOutputDemandDenialKind::SettlementProvenance(reason)` and `WorthQueryOutputSettlementProvenanceDenial` to distinguish absent original or receipt owners, present foreign owners, publication, reused settlement and restored checkpoint disagreement. Descriptions grant no settlement authority. | [Retained cause courts](../plans/WORTH-query/execution-retained-causes.md) |
| Identify the performed action and its fulfilled required root | `settlement.performed_source()` borrows the original action provenance; `source.receipt()` names the action before output production. `source.root_fulfillment()` retains the actual source and qualified root output occurrences with the original performed/reused/recovered posture. It grants no current permission and does not imply producer re-execution or current whole-tree readiness. `root_receipt()` describes the root producer. A read-origin tree returns `None`. | [Required output ownership](build-an-application.md#54-mutations-with-required-outputs) |
| Save query values for later inspection | Call `retain_projection_for_inspection()` before executing each query you will compare or materialize. Capture supports complete one-shot field/relation projections, including empty results. | [Retain original values](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#original-disclosed-projection-custody) |
| Declare who may inspect a query | Register `ApplicationQueryInspectionDefinition<Schema, Binding>`. Inspection metadata is separate from payload disclosure; comparison and materialization also require diagnostics. | [Inspection contracts](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#optional-query-inspection-metadata-meaning) |
| Compare original query results | Use `fresh.inspect::<Binding>(&after).why_changed(&before).reference_only()` with current metadata and diagnostic access. Both originals need saved complete projections. | [Compare results](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#paired-original-comparison) |
| Explain a query result or authored operation | Save the right originals, admit current inspection access, then choose reference, comparison, producer or materialized evidence. | [Inspection walkthrough](build-an-application.md#inspect-original-source-and-query-evidence) |
| Inspect the semantic evidence of a conditional evaluation | Request conditional history in a freshly admitted connected inspection, then read `semantic_observations()`, `performed_signal_invalidation()`, and `lowering_projection()` on `WorthQueryMaterializedConditionalHistory`. These DTOs describe the exact original evaluation and carry no snapshot reader. | [Conditional history](../workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/causal_inspection/application_inspection/history.rs) |
| Inspect an exact inspection admission refusal | Read `denial.owner_refusal()` for the borrowed original authorization, capability, scope, security, governance, principal, installation, diagnostic contract, graph admission, reporting input, session start, graph read, read terminal, diagnostic admission or producer capture cause. `Governance` identifies admission; `DiagnosticPreparationGovernance` identifies diagnostic preparation, each retaining its exact governance kind. Graph admission through `host::admission::graph_obligation` distinguishes `PlanIdentityExhausted` from `CapacityReservationIdentityExhausted`. `ForeignTarget` identifies an original-target binding mismatch. Handle `WorthQueryApplicationInspectionOwnerRefusal` through `host::causal_inspection`; producer capture diagnostics and `WorthQueryApplicationQueryInstallationDenialKind` are nameable there. Fixed cases also distinguish missing capabilities, source/comparison failures, parameter-binding mismatch and report/plan refusals. Common kernel and storage failures carry `WorthQueryApplicationInspectionStage`, including report identity versus bridge. `DiagnosticComparisonDenial`, `WorthQueryManagedGraphReadDenial` and `WorthQueryInspectionReadTerminalDenial` are nameable through the same facade. Resource and canonical details retain their existing projections. | [Inspection walkthrough](build-an-application.md#inspect-original-source-and-query-evidence) |
| Distinguish canonical inspection report stages | Match `host::causal_inspection::WorthQueryApplicationInspectionCanonicalRefusal` and its `WorthQueryApplicationInspectionStage` slot to retain `ReportIdentity` versus `ReportBridge` for basis, digest, sort, accounting or allocation refusals. | [Retained cause courts](../plans/WORTH-query/execution-retained-causes.md) |
| Read failed-rebase currentness | Match `own_effect.at_own_publication(original_is_selected)` as `FactlessCurrentness::{Current, Superseded, Undecidable}` through `host::causal_inspection`. `RebaseVerificationReason` keeps the exact categorical refusal and indexed denial; native fact positions remain with their private retained-fact reader. | [Inspection walkthrough](build-an-application.md#inspect-original-source-and-query-evidence) |
| Inspect Native decision-read preparation refusal | Read `HandlerExecutionDenial::native_decision_refusal()` for the exact retained Native stop from ordinary or managed-index handler decision preparation. The borrowed diagnostic grants no read authority. | [Application walkthrough](build-an-application.md) |
| Inspect an authored source without a query | Use `fresh.inspect_source::<SourceDisclosure>(&receipt).why_performed().reference_only()`. Public metadata uses `execute()`; governed metadata uses `execute_governed(source_metadata)`. | [Source-only inspection](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#source-only-inspection) |
| Connect a source to the output it created | Use `.why_observed().caused_by::<SourceDisclosure>(&source_receipt)` with independent query/source metadata and diagnostics. Pass the authored source occurrence, not an equal rewrite or the producer publication receipt. | [Creation connection](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#sourceproducer-connection) |
| Explain output when the query omits the authored input | Give the source and query separate disclosure bindings and admit each independently. Their subjects and parameter values may differ. | [Independent bindings](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#independently-admitted-source-and-query-connection) |
| Distinguish changed from equivalent producer output | Opt into `output_equivalence()` for one Required standard-u64 field on an exactly-one Preserve role. Inspect with `.evaluated_by::<SourceDisclosure>(&source_receipt)` and independent source/query admissions. | [Output evaluation](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#performed-producer-output-evaluation) |
| Check what evidence was retained | Read `report.evidence_availability()` or a comparison's before/after availability. These are snapshots; missing capture does not establish expiry or producer absence. | [Availability](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#original-evidence-availability) |
| Read optional conditional history | Select `WorthQueryApplicationMaterializationRequest::conditional_history()` or `.with_conditional_history()` on connected rich inspection. Handle eviction, omission and capacity denial explicitly. | [Conditional history](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#optional-conditional-execution-history) |
| Read an original query's saved values | Select the `QueryInspection` evidence family with `.why_observed().materialize(...)` with metadata and diagnostics. The view reads original fields and nested rows after later state changes. | [Materialize query values](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#rich-original-query-materialization) |
| Read source effects and the producer explanation together | On a `caused_by` or `evaluated_by` request, select `.with_source_effects().with_producer_evidence()` and admit both subjects. | [Connected values](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#rich-connected-source-and-producer-evidence) |
| Read source values without retaining a query | Use `.inspect_source::<SourceDisclosure>(&receipt).why_performed().materialize(...)` with `WorthQueryApplicationMaterializationRequest::source_effects()` with current source metadata and diagnostics. The owned result can outlive the receipt. | [Materialize source effects](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#rich-source-only-inspection) |
| Explain a cleared optional input | Keep the source receipt that performed the clear/removal and the producer's completed absence read. Equal None or a no-op clear does not create another absence occurrence. | [Absence evidence](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#canonical-absence-evidence) |
| Remove an Optional struct parent without weakening field authority | Declare `OperationRemovesAspects<Operation>`, all child decision reads and `operation_remove_aspect`; call `CandidateWriter::remove_aspect` on the genuine completed target. Complete installed read closure and Optional parent authority are required. Required siblings use `optional_aspect_field` only to interpret genuine parent absence; missing Required content in a present parent refuses. | [Causal inspection](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#public-optional-struct-removal) |
| Store ordered, identity-free numerical content at every size | Declare `ApplicationContentBinding` and supply its recipe from the value type's `Scalar<T>::content_format()` in the fragment binding set. `ApplicationContentReferenceBinding` carries format-bearing references through their owned scalar codec. Request the installed interpretation with `content_field`. `DecisionReader::content`, `BeforeDecisionReader::content`, invariant read views, invariant and operation projections, and computation readers return admitted immutable payload custody through the same typed `content(entity, content_field(...))` admission path. The field is the dependency and each reader retains its original request and work allowance; predecessor content uses the loan's historical basis and the explicitly declared predecessor operation's field grant; `CandidateWriter::initialize_content` and `write_content` atomically stage Native bytes plus the reference. Managed Source rows lend the same installed content with `row.with_content(selector, Format, callback)`. Demanded preimages and declared correction content outputs retain genuine Native custody through the existing publication seal. Native owns format/version, integrity, retention, recovery and the 16 MiB complete-frame ceiling. Larger frames refuse before effects. | [Content boundary](../plans/WORTH-query/milestone-9.19-k1c-content-boundary.md) |
| Declare a foreign domain value through its entry facade | `decl::application_schema::ValueSeedDelegate` supplies the root grammar via `ApplicationCanonicalValueContract::delegated`, `encode_delegated_canonical_value`, and the bounded or admitted delegated decoder. The existing canonical codec borrows the foreign value without requiring a platform trait on its pure owner. | [Typed invariant refusals](build-an-application.md#typed-refusal-from-installed-invariants) |
| Check consumer domain values for hidden references | Run `boundary-check domain-values --root <consumer> --registry <toml>` from the SDK tool. Cargo metadata uses `--no-deps`; no consumer compilation occurs. Marked and manual canonical bindings require a posture and reason. BC9019 walks domain values and exceptions through nested fields and aliases; diagnostic payloads retain registration checks. | [Domain-value source guard](build-an-application.md#inline-opaque-values), [Checker CLI](../tools/boundary-check/README.md) |
| Configure World resources | Pass `RuntimeWorldBudgets`, a clock, invalidation resources and an execution policy to `host::runtime::WorthQueryProductWorldResources::new`. Use `RuntimeWorldBudgets::without_policy_limits()` for standard installation, or install deliberate finite policies. | [World resources](build-an-application.md#runtime-world-policy-ceilings) |
| Start a single-process application with named limits | `host::application_installation::WorthQueryApplicationLimits::ordinary_serial(clock)` installs serial canonical execution without World population ceilings. `WorthQueryApplicationLimits::bounded_serial(clock)` starts from the inspectable `WorthQueryBoundedApplicationLimits::DEFAULT_BUDGETS`; `.with_branches`, `.with_history`, `.with_observations`, `.with_publication`, `.with_recovery`, `.with_retention` and `.with_custody` replace one budget group verbatim, and `.install()` validates through `WorthQueryProductWorldResources::install` with the same typed `RuntimeWorldBudgetDenial` as explicit assembly. `.with_query_profile` and `.with_signal_budget` apply to any limits; on the bounded preset they and `.with_execution_policy` replace its serial policy, query profile and conditional budget verbatim before `.install()`. | [Serial presets](../workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/application_installation/limits/serial_presets.rs), [preset/explicit court](../workspaces/worth-query/crates/worth-query-court-decl-host-integration/tests/worth_query_court_decl_host_integration/host/application_startup/limits_presets.rs) |
| Authenticate the local desktop process | Admit `host::admission::authenticated_principal::WorthQueryLocalProcessPrincipal::new(identity, Audience, Method, lifetime)` (declared vocabulary types) with `local.admit(schema, clock)` or `admit_authentication_adapter`, then call `authenticate_local(&scope)` on the calling thread; no executor or waker is involved. The proof is the ordinary sealed `WorthQueryAuthenticatedExternalPrincipal`: audience, method, clock and interruption refuse in admission, and unmapped, disabled or expired identities refuse at request admission exactly as for remote adapters. | [Local principal](../workspaces/worth-query/crates/worth-query-admission/src/authenticated_principal/local_process.rs), [Directory Home court](../workspaces/worth-query/crates/worth-query-court-decl-host-integration/tests/worth_query_court_decl_host_integration/host/application_startup/local_principal.rs) |
| Own admission time | The Home time basis retains `WorthQueryAdmissionClock`; pass that same observer to request scopes and authentication-adapter admission. The world retains `WorthQueryAdmissionTimeController` when deterministic hold/advance is required. Authentication, request deadlines and retained authentication events use that monotonic timeline; a foreign observer refuses before authentication work. | `host::admission::authenticated_principal`; `WorthQueryRuntimeClock::admission_clock` |
| Configure Query reads and output settlement | Use `WorthQueryApplicationQueryResourceProfile::new(concurrency)` for graph-work concurrency and `WorthQueryOutputDemandResourceProfile::standard()` for settlement. Convenience settlement continues on `Progressed`, parks on `Pending`, and returns `Settled` when complete. Retain returned owners for later advancement or close. | [Query resource policies](build-an-application.md#ordinary-query-resource-policies) |
| Run a declared fixed action whose source feeds required outputs | Declare `.action::<Binding, Delivery>() ... .finish_action()` and its exact `ApplicationActionReference`; `…idempotency_owned(key)?.retain_operation::<Program, Action>(&runtime)`, then `operation.advance(&fresh_request)`. Construction reuses the native governed root-artifact/source guard before effects; invalid locality/change/dependency metadata returns the original description with `WorthQueryOperationConstructionDenial::OutputSource`. Replay rejoins registered outputs without rerunning the handler; unavailable registration returns terminal historical evidence. A live fixed owner exposes `release_cleanup(&mut self, &fresh_request) -> Result<WorthQueryOperationCleanupReceipt, WorthQueryOperationCloseDenial>` and Initial-only `close(self, &fresh_request) -> Result<WorthQueryClosedOperation, (Self, WorthQueryOperationCloseDenial)>`; cleanup release advances no business work and does not make a partial operation closable. Terminal `managed_cleanup_failures()` observes every actual failed Native owner in a coupled edit; release/close retain and discharge the complete collection. `managed_cleanup_receipts()` exposes every genuine release receipt while `close_with_evidence` preserves the original refusal. Settlement supports optionally bounded `read_current_with_policy`, original-basis `read_historical`, and refusal-preserving `close`; explicit `ApplicationNoProjection` uses `deliver_current` without a query. `ApplicationQueryBatchProjection<Read, N>` and `ApplicationFixedBatchDelivery` bind an ordered original-input selector array; `read_batch_current` and its policy form use one native aggregate loan and complete-only publication, while `read_batch_historical` retains the original basis; synchronous fixed edits refuse atomically with their real producer cause and unchanged source/head. Deferred fixed ingress and its unavailable completion are postponed in [#120](https://github.com/recnepspencer/worth/issues/120); `terminal.output_unavailable()` refuses typed `DeferredFixedCompletionUnsupported` naming that issue. A genuine deferred correction can complete native unavailability through its direct required-leaf handle, with current authority and cleanup eligibility; saved source with no current output is not positive settlement | [Build §5.4](build-an-application.md#54-mutations-with-required-outputs), executable `consumer_root/…/application_program/fixed_delivery.rs` |
| Declare discovered output delivery meaning | `ApplicationDiscoveredActionDelivery` selects an actual discovered root and closed `ApplicationOutputProjection`; query and bounded batch traits bind pure original-input selectors. Declaration/installation alone grants no runtime admission or current delivery | [Declared output delivery shapes](../workspaces/worth-query/docs/foundations/ordinary-application-front-door.md#declared-output-delivery-shapes) |
| Own a discovered action through recovery, fanout, delivery and cleanup | `retain_operation::<Program, Action>` selects `WorthQueryDiscoveredOperation` from installed discovered delivery meaning. Fresh-request advancement preserves original input/key/preconditions/source, native committed-retention failure and registered replay. Settled scalar/batch/no-projection delivery checks the complete original aggregate at the same observation and phase as its declared read; history and close preserve custody on refusal | [Owning discovered actions](../workspaces/worth-query/docs/foundations/ordinary-application-front-door.md#owning-discovered-actions) |
| Validate an explicitly driven discovered aggregate at one retained observation | `request.at(&observation).require_current_discovered_program_outputs(&settlement, maximum_work)` checks the original complete root and dependent discovery facts plus every retained output settlement with one native comparison meter. Empty original discovery still carries negative evidence; native retired roots keep original membership but require no invented output settlement. Refusal borrows and preserves the aggregate. This deliberate native guard alone does not run a delivery query; the owning discovered entry composes both | `consumer_root/.../application_program/discovered/currentness.rs`, host `discovered_currentness_contract` |
| Own a declaration-authorized no-output action | Declare `.action::<Binding, Delivery>() ... .finish_action()` with `ApplicationSourceCompletion`; `…idempotency_owned(key)?.retain_operation::<Program, Action>(&runtime)` returns `WorthQuerySourceOnlyOperation`. The owner retains the exact installed runtime beyond the construction borrow; `into_runtime_for_cleanup()` explicitly abandons ordinary retry meaning and returns the exact runtime plus its actual cleanup collection. Retain both: failed managed-run cleanup has no publication recovery record. `managed_cleanup_failures()` exposes every original failure; cleanup and close retain every genuine release receipt and any remaining logical recovery owner. `release_cleanup(&fresh_request)` discharges the complete collection without settling uncertain business evidence. Each `advance(&fresh_request)` returns original custody, completion, or terminal evidence; completion and terminal custody expose refusal-preserving `close(&fresh_request)`. Unexecuted `Initial` custody also permits fresh close after a denied first advance; arbitrary unresolved advancement does not. Recovered completion carries native receipt/publication evidence, without an invented handler result. Retained mode uses `advance(&fresh_request, maximum_history_work: Option<NonZeroUsize>)`; `None` adds no history work ceiling, while a finite bound remains a caller choice. It delivers the exact native original World observation after replay/recovery; bounded history refusal retains evidence for retry | [Retained delivery guide](../workspaces/worth-query/docs/foundations/source-only-retained-delivery.md), executable [SourceOnly retention courts](../workspaces/worth-query/crates/worth-query-testkit-certification-operation/src/certification/application_graph/source_only.rs), [owning API](../workspaces/worth-query/crates/worth-query-publication/src/application_entry/operation/source_only.rs) |
| Drive a source-only command across interactive frames | Retain its source custody across requests, then advance it with fresh admission and close its returned operation. | [Source custody](../workspaces/worth-query/docs/foundations/source-only-retained-delivery.md) |
| Install recurring desktop timed intents and pump bounded reopen catch-up | Build the conditional node contract once with `host::temporal_contribution::WorthQueryDesktopTemporalNodeSpec::from_fields(..)` (`.package_contract(..)` and `.conditional_binding(..)`), pair a caller-pumped monotonic clock via `WorthQueryDesktopClockSource::new(..)` (no background threads or hidden ambient clocks), use `WorthQueryAlwaysReadyTemporalPredicate` when lifecycle and due time alone gate execution, and install in one call through `install_desktop_temporal_clock_operation(installation, WorthQueryDesktopTemporalBindingSpec { .. })` returning `WorthQueryInstalledDesktopTemporalClock` (the sole implementor of sealed `WorthQueryDesktopTemporalHomeBinding`, pairing the runtime handle and caller-pumped clock handle from one source; low-level `pump_temporal_catch_up_until` / `pump_temporal_catch_up_until_observing` reject foreign handles with `ForeignClockHandle`). For recurring intents, return `WorthQueryTemporalOccurrenceOutcome::Reschedule { .. }` from `WorthQueryTemporalOperationInvoker::next_occurrence` and configure sealed `WorthQueryTemporalDueField::new(due_field)` so Query observes, verifies against the projected due coordinate, and updates `revision`, `lifecycle`, and `due` atomically in the same commit. On reopen or foreground ticks, use `session.schedule().catch_up_until::<Binding>(now, policy)` under the Session's sign-in and execution policy. The clock is Home-wide per binding and occurrences fire on the Session's branch. The low-level `pump_temporal_catch_up_until` and `pump_temporal_catch_up` functions take the runtime, branch, installed clock binding or handle, and an explicit execution request. Their `_observing` forms stream delivery batches. Catch-up is bounded by `MAX_TEMPORAL_CATCH_UP_STEPS`, preserving owed granular invalidation batches via `take_granular_invalidation_batches()` or the streaming callback, and returning `WorthQueryTemporalCatchUpReport` with `fired()`, `skipped()`, `remaining()`, and typed `CaughtUp`, `StepLimitReached`, `BudgetExhausted`, `Cancelled`, `AuthorizationRefused`, `OperationRefused`, `Backpressured`, `ClockStopped`, `BlockedByRetainedDecision`, `ObservationFailed`, or post-progress `StepRefused` status. Authoritative lifecycle, bounded projection, operation effects, and fresh principal admission remain strictly caller-owned; OS background wake while the desktop app is closed remains outside WORTH. | [Build: desktop temporal contribution and reopen catch-up](build-an-application.md#desktop-temporal-contribution-and-reopen-catch-up), [desktop temporal courts & 64-seed DST](../workspaces/worth-query/crates/worth-query-court-decl-host-integration/tests/worth_query_court_decl_host_integration/host/temporal_catchup/mod.rs), [TLA+ spec](../specs/tla/temporal_catchup/TemporalCatchup.tla) |
| Declare a portable conditional node | Use `decl::facade::conditional::WorthQueryPortableConditionalNodeDeclaration::declare` for an operation or computed node, or `workflow_stage` for a stage output. Select `.temporal(condition, wake)`, `.delta_threshold(dependency, threshold)`, or `.predicate::<Family>(parameters, trigger)`, then finish the node and include it in the operation or stage's conditional inventory. | `decl::facade::conditional`, `host::domain` | Use `WallClock` for Unix deadlines and either declared clock posture for absolute named coordinates and intervals. `ExplicitTick` belongs to the selected clock's timeline. A wall-clock source declares `WorthQueryNamedClock::WAKE = WallClock`; installation verifies the posture before the first reading. Query routes observations through the installed named clock handle. |
| Author temporal conditions and interval cadence | `decl::facade::conditional::TemporalConditionSpec` offers `after`, `at_or_after`, `debounce`, `throttle`, `stale_after`, and `interval(period, anchor, missed_tick)`. Set it with `WorthQueryDesktopTemporalNodeSpec::with_temporal_condition` and use `first_due_from` when authoring the durable due field. Recurring invokers can implement `next_occurrence_on_schedule` and use the supplied Signal successor coordinate to write the next occurrence. The same conditional vocabulary offers `aspect_filtered`, `delta_threshold`, and `previous_value(ordinal)` for the provider observation view. | `decl::facade::conditional`, `host::temporal_contribution` | The application persists each authored due coordinate. At a named-clock observation, matching Relational commits restart the Debounce quiet period or StaleAfter freshness deadline, and Throttle keeps the first trailing deadline for the burst. Signal applies the interval missed-tick policy, and the recurring commit advances the rule row before Bridge advances its wake. |
| Consume granular deltas from one installed clock step | Select a product, open its `conditional_clock(execution, handle)`, then call `port.observe_deltas(execution, deliver)`. `WorthQueryRecurringNode::reference()` checks its declared node identity and returns a typed result. | `host::primary_graph`, `host::temporal_contribution` | The callback receives nonempty exact batches and refresh-required notices under the original request after the observation releases its owner guards. The caller can retain the same batch for Query admission. |
| Write a generic command or query helper with one bound per role | `host::application_entry::WorthQuerySourcelessMutation<S>` / `WorthQuerySourceMutation<S>` for the intent, `WorthQuerySourceCompletionAction<S, I::Binding>` for the action, and `WorthQueryProjectedQuery<S>` (rows `WorthQueryProjectedValue<S, Q>`) for a query bundle the binding bounds of `idempotency_owned`, `retain_durable_operation`, `advance` and `execute`. They are blanket-implemented for every qualifying binding and grant no admission. | [Bundled bounds and fences](../workspaces/worth-query/crates/worth-query-host/src/source_custody_contract.rs) |
| Retry a mutation safely | Keep the stable original key, typed intent and product affinity. A journal-only Directory reopen admits fresh authority; an exact keyed retry can return `RecoveredCommitted` and the original recorded receipt without handler replay. Changed intent refuses `IdempotencyIntentDrift`; stale/foreign selection refuses before effects. Keep pending/unpublished or indeterminate owners and follow their typed recovery/close route. Response loss alone does not permit a new key or another effect. Retain the move-only MemoryOnly operation returned by `Progress` or `Refused` and supply a fresh authorized request to its next `advance`. Retry delivery through its actual settled owner; terminal custody supports evidence inspection and close. Row/result-set expectations remain tied to their original runtime. Reconcile ambiguous external effects through their domain recovery owner before choosing a new operation. | [Commit, retry and close](build-an-application.md#commit-retry-and-close-a-directory-home), [Host retry contract](../workspaces/worth-query/crates/worth-query-host/README.md#commitment-and-same-key-retry) |
| Read what a Directory Home recorded for an external dispatch | Every physical contact is recorded in the Home before the installed transport is called, and observed exactly once after it. `runtime.durable_dispatch_custody(&correlation_token)` returns the latest recorded attempt and its observation (`Completed`, `Acknowledged`, `ProvenNoEffect`, `Unresolved`) for the token carried by the committed outbox record and by every `WorthQueryExternalDispatchRequest`. Payload rejection is a first-class `ProvenNoEffect(PayloadRejected)` outcome in live dispatch, published aftermath and the durable journal; it is never an unresolved failure. The record grants no dispatch authority and is `None` on a memory-only Home. A Directory Home retains dispatch and inbound completion custody across graceful close and reopen; readmission contacts no transport and reexecutes no handler. Home causal names bind stable Home/World coordinates and the actual journal attempt position; Product source commitments keep durable meaning across fresh admission while live epochs remain fenced. Recoverable aftermath records its claim and terminal disposition through the same Home journal; direct recovery-claim minting uses that same installed custody. After a process kill with an attempt durable and no recorded observation, reopen admits every unobserved attempt and durably records `Unresolved(UnknownProviderOutcome)` before service so reconciliation, safe retry, compensation, or authentic callback completion can resolve it under the rail's contract. | [Durable dispatch custody](../workspaces/worth-query/docs/execution/application-aftermath-and-recovery.md#durable-dispatch-custody-on-a-directory-home) |
| Retire or revoke an inbound source across a graceful Home reopen | `retire_inbound_occurrence_source` and `revoke_inbound_occurrence_source` record Home-level facts before Directory success. Fresh verifier installation and audience configuration preserve that posture across every slot for the same source. Retirement cannot downgrade revocation; unsettled control publication fences consumption. Source controls are supported independently of inbound-completion custody. | [Home-level source controls](../workspaces/worth-query/docs/execution/application-aftermath-and-recovery.md#home-level-inbound-source-controls) |
| Preserve an inbound callback or transport completion across graceful reopen | Accepted message identity, original audience, pending work, deduplication, terminal acknowledgement and exact-message expiry survive. Fresh verifier configuration cannot replace an accepted or selected transport audience. `maintain_inbound_occurrences` continues retained obligations; recorded completed transport observations never contact the rail again. Canonical terminals rebuild from actual Native and World sources. A live durable `ProductUnpublished` completion follows `ReopenRequired`: close may refuse with its original Home, and the caller ends that ownership and opens through Host before continuing the original. Crash recovery remains uncertified. | [Durable inbound custody](../workspaces/worth-query/docs/execution/application-aftermath-and-recovery.md#durable-inbound-custody-on-a-directory-home) |
| Retain an external recovery claim across graceful Home reopen | The Home records claim identity, original deadline and terminal status. A fresh selected original-intent admission reissues current-incarnation capability for the same live claim. Deferred Drop disposal and material-pin release require funded maintenance or close. | [Durable recovery claims](../workspaces/worth-query/docs/execution/application-aftermath-and-recovery.md#durable-recovery-claims-on-a-directory-home) |
| Configure a Home's runtime placement and diagnostics | Use `WorthQueryHomeConfig` to select Bridge posture, Bridge diagnostics tier, Bridge diagnostics retention budget, and Signal runtime policy independently. Desktop defaults use Operational posture, Standard Bridge diagnostics, and serial World placement. Supply a process `ExecutionAuthority` through `with_execution_authority` to lease the installed World's execution policy. Read `bridge_policy_provenance_report()` for the installed Bridge baseline and `explain_last_bridge_action()`, `explain_last_bridge_route()`, and `explain_last_bridge_evaluation()` for retained Bridge explanations. Use `materialize_signal_runtime_diagnostics()` for the live root Signal branch. Select runtime policies again when reopening a Directory Home. | [Home configuration](../workspaces/worth-query/crates/worth-query-host/src/application_home/home_config.rs), [Home diagnostics](../workspaces/worth-query/crates/worth-query-host/src/application_home/runtime_diagnostics.rs) |
| Reopen a Directory Home after a kill | Open the same `Directory(path)` in a fresh process. A Native effect without its World occurrence is retained as recovered `ProductUnpublished` custody and the same key continues it without rerunning the handler; a no-effect original is durably released before service and its key then executes fresh once; a Signal effect with its recorded open is readmitted; a commit carrying a conditional definition killed with only Native's effect durable continues by performing its recorded Signal leg once (release stays available until the leg begins; a leg the reopened program does not prepare refuses `SignalLeg` before any Signal effect), and a closure Signal leg in a Directory commit refuses `UnrecordableSignalLeg` before any owner effect; an unresolved branch creation is decided before service: released with no owner fork, otherwise continued (a kill between Native's and Signal's forks completes Signal's planned fork once, at the recorded basis); an interrupted program transition resumes when reopened with the same transition request (a changed plan refuses `TransitionPlanDrift`, a different successor `TransitionPending`); a kill during close's checkpoint publication recovers the pre-close committed state. A managed run, managed cleanup obligation or application-resource request outstanding at the kill is cold-released before service: it keeps its original, reports `cold_release` (`Abandoned` or `ReleaseOutstanding`, never a completion), no longer refuses graceful close and discharges through the ordinary door; a mandatory owned-async request is never cold-released. A conditional decision whose commit answer was lost (`Indeterminate`) is classified before service by World's state for its key: published finishes it (a retry returns the original), no committed open releases it as no-effect (the key executes fresh once), a recovered unpublished original joins it and the retry continues that original without rerunning the operation; a temporal operation killed between commit and response re-executes to its original occurrence once. A workflow killed between steps or mid-step keeps its instance, approvals and keys; its running computation is cold-released and the instance is not cancelled. Unobserved external dispatch attempts are durably recorded as `Unresolved(UnknownProviderOutcome)` before service so recovery handles and authentic callbacks resolve them without redispatch. Split-completion corrections, live original owners, and divergent-branch corrections recover across kills. Track C1–C3 crash-recovery cases and C5 retirement are complete; Track C4 / Landing 3 runs the exhaustive adversarial crash oracle and Tier-3 certification. | [After a crash](application-home.md#after-a-crash-or-unclean-close) |
| Diagnose a damaged Directory Home open refusal | The temporary D18 `UncleanRecoveryUnsupported` refusal surface and `unclean_recovery_unsupported()` accessor have been retired (C5). Damage-shaped owner mismatches (a Signal effect with no recorded open or a Native branch fork with no creation intent) refuse before service directly as `WorldReadmissionDenial::OrphanSignalAssociation` and `WorldReadmissionDenial::MissingCreationIntent`, while contended or discard-pending opens report `refused.physical_refusal()` (`MutationOwnerContended` / `DiscardPending`). | [After a crash](application-home.md#after-a-crash-or-unclean-close) |
| Recognize a contended or discard-pending Home open | `refused.physical_refusal()` returns `Option<&host::ApplicationHomePhysicalRefusal>`; match its `kind()` against `host::ApplicationHomePhysicalRefusalKind::MutationOwnerContended` or `DiscardPending`. Complete an interrupted discard with `host::discard_home`. | [After a crash](application-home.md#after-a-crash-or-unclean-close), [Discard](application-home.md#discard) |
For a descriptive full physical coordinate, `relation_where_entity(relation,
nested, parameter)` uses `EntityRefApplicationValueBinding` and the existing
foundational EntityId scalar. It selects only actual live members of the
admitted relation, with full generation equality and complete empty/positive
support. It neither readmits an entity from the coordinate nor resolves a
logical successor; ordinary root/READ/disclosure controls remain mandatory.
The cost is the bounded relation roster traversal.


| Inspect a source admission refusal | Source bind, preparation and pending consumption check runtime ownership, installed seal and type, then current request authority before source reads or binding changes. `WorthQuerySourceExpectationDenialKind::AdmissionAuthorization` is a unit kind; `WorthQuerySourceExpectationDenial::authorization_denial()` retains the original authorization denial, including cancellation, expiry and native resource causes. These types are public through the Decl/Host reexports. Host's `WorthQueryRequiredOutputPreparationDenial::from(source_denial)` retains that cause as a dependency refusal, whose `recovery_posture()` describes retry. | [Source denial owner](../workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/application_query/observed_source/denial.rs) |
| Retain and resume an original operation after graceful Directory reopen | Call `description.retain_durable_operation::<Program, Action>(&fresh_request, runtime)`, then consume its quiescent owner with `handoff_for_reopen`. After Home reopen, fresh authentication and `WorthQueryOriginalOperation::{readmit_native, readmit, readmit_from_query}` recover the same original identity through Query DATA, World idempotency and existing required-output custody. Old tokens refuse `StaleIncarnation`; missing ownership material refuses explicitly. Logical UI status uses this owner. The Bank HTTP server opens a Directory Home through `bank_server::open_bank_application_home`. | [Durable original owners](../workspaces/worth-query/docs/execution/durable-original-operation.md#retain-an-original-operation-across-graceful-reopen) |
| Retain and reconstruct canonical mutation input data | Use `ApplicationEncodedInput::capture_for_retention()` and retain the capture's `recorded_bytes()`. `decode_retained(bytes, original_digest, bounds)` or `decode_retained_with_seed` checks the current protocol, binding, whole-stream identity, bounds and fresh value validation. A changed value or noncanonical reconstruction refuses. Fresh operation admission and durable Home custody keep their own gates. | [Canonical input codec](../workspaces/worth-query/crates/worth-query-declaration/src/application_operation/binding/identity/recorded_input.rs) |
| Install a conditional definition without its temporal runtime | Bind the installed node with `.bind_authored_host_predicate_provider(provider)`, declare its named clock, then call `installation.bind_conditional_definition(clocked)`. This retains genuine declaration membership; clock observation returns typed `NotReadmitted` for phase 7. Provider owners describe complete portable parameters and reconstruct them from fresh installation services. | [Definition authoring installation](../workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/conditional_operation/installation/definition_authoring.rs), [Authored provider recovery](../crates/worth-runtime-bridge/README.md#authored-conditional-definition-recovery) |
| Publish an authored output-readiness condition with an ordinary mutation | `bind_output_readiness_definition::<Producer, ...>(installed_node, delivery_ordinal, provider)` returns the definition handle retained by the existing conditional contribution. The ordinary `DecisionReader::prepare_conditional_definition` and `CandidateWriter::advance_conditional_definition` path publishes actual Relational and Signal changes together. The authored condition is evaluated at output readiness and reconstructed by its fresh decoder; the unit clock type adds no temporal runtime. The combined Bank graceful fresh-process journey exercises this entrance. | [Readiness installation owner](../workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/conditional_operation/installation/output_readiness_definition.rs) |
| Control who may do what | `decl::worth_query_capability!`, `decl::worth_query_policy!`, `decl::application_capability`; a binding declares `ApplicationCapabilityMutationBinding` and capability admission; its owning operation freshly admits the capability at execution and unpublished recovery | [Authorization and elevation](../workspaces/worth-query/docs/capabilities/application-authorization-and-emergency-elevation.md) |
| Observe an original elevation lifecycle result without minting phase custody | `request.observe_capability_lifecycle_idempotency_in_program(program, principal_binding, capability, operation, input, key, preconditions)` freshly authorizes the installed operation and returns immutable recorded meaning or a typed pending/refusal result. Keep actual predecessor owners for transitions. | [Lifecycle retry](../workspaces/worth-query/docs/capabilities/application-authorization-and-emergency-elevation.md#lifecycle-retry-observation) |
| Require different people for different duties | `decl::application_capability::ApplicationCapabilityActorComposition::new(ApplicationCapabilitySeparationOfDutyRule::when(..), ApplicationCapabilityDistinctActorRule::when(..), ApplicationCapabilityRecordedActorRule::not_applicable())` inside `ApplicationCapabilityComposition::new(..)`. Each rule is a graph path from the principal | [AI README: capability authorization](../workspaces/worth-query/docs/AI_README.md#capability-authorization); worked use: `workspaces/worth-query-bank-world/crates/bank-domain/src/schema/estate/capability_composition.rs` |
| Require the original workflow actor to be present and compare it with the acting principal | `ApplicationCapabilityRecordedActorRule::required(ApplicationCapabilityRecordedActorRequirement::new(source, role, comparison))` in the capability actor composition, paired with `ApplicationWorkflowActorPolicy::for_approval::<Spec, Binding>(source)` or `for_operation` on the spec | [Workflows: recorded actors](../workspaces/worth-query/docs/foundations/workflows.md#recorded-workflow-actors) |
| Create a subject and enroll it atomically with owning recovery | Declare `creation.enroll_in_workflow::<Spec, Binding, Role>()`, install `birth_operation`, and prepare native `RequiredWorkflowBirth`. Capture one original descriptor, then `for_workflow_birth::<Spec, Role>(&workflow, &required)?.retain_operation::<Program, Action>(program)` selects the declared SourceOnly owner. Frozen input/key and actual one-shot birth authority survive refusal, keyed/unpublished recovery and cleanup; `into_parts` recovers effect-free bound custody. | [Workflow-enrolled creations](../workspaces/worth-query/docs/authoring/workflow-enrolled-creations.md) |
| Run a multi-step process | A workflow: `decl::application_program::ApplicationWorkflowSpec`, `ApplicationWorkflowDefinitionBuilder`; host lanes `prepare_workflow_publication`, `prepare_workflow_instance_start`, `prepare_workflow_proposal`, `prepare_workflow_advance` | [Build §6](build-an-application.md#6-author-publish-and-run-workflows), [Workflows](../workspaces/worth-query/docs/foundations/workflows.md) |
| Retain workflow vocabulary with its Home | `home.retain_workflow_spec(installed_spec, signing_owner)` registers workflow meaning in the existing Home runtime. Borrow `workflow_vocabulary::<Spec>()` at the request boundary. Refusal returns the original Home, spec and signing owner | [Application Home](application-home.md) |
| Read a past commit for an audit view | `session.snapshot_at_commit(&receipt, work)`, `snapshot_at_recorded_commit(durable_commit, work)` or `snapshot_at_original_receipt(&recovered, work)` return an ordinary `WorthQuerySessionSnapshot` pinned at that commit of the session branch; `CommitUnavailable` refuses a commit outside its bounded history. Reads still admit the principal at the head. | [Pin an earlier commit](../workspaces/worth-query/docs/capabilities/causal-audit-reads.md#pin-an-earlier-commit) |
| Read a record's governed change log in one call | `session.record_history::<History>(host::audit::WorthQueryRecordHistoryRequest { subject, read, metadata, limits })` (or on a snapshot) captures, opens and pages the installed history with both capabilities admitted per page; returns owned `ProductCommit`/`Change` steps with commit, version, structural change and changed aspects. No actor attribution. `denial.is_retired_history_gap()` names a walk that reached a retired parent (retain a snapshot or receipt per commit to keep history walkable). | [Record change log](../workspaces/worth-query/docs/capabilities/causal-audit-reads.md#read-a-records-governed-change-log) |
| Read a workflow instance's transition audit trail | `snapshot.workflow_audit::<Spec, Subject, Audit>(vocabulary, WorthQueryWorkflowAuditRequest { .. })` follows `read_workflow_history` continuations at the pinned commit; each transition's `audit()` carries the recorded advancer, executor, proposer and approver where the audit read admits them. | [Audit trail](../workspaces/worth-query/docs/capabilities/causal-audit-reads.md#read-a-workflow-instances-audit-trail) |
| Explain why a record is in its state | `snapshot.causal_timeline::<History, _, Subject, Audit>(record, vocabulary, workflow)` (or `session.causal_timeline`) reads the record change log and the workflow audit trail at one pinned commit; the streams are kept separate, never joined by inference. | [Causal timeline](../workspaces/worth-query/docs/capabilities/causal-audit-reads.md#combine-both-at-one-commit) |
| Explain what an authored operation wrote, field by field | `session.source_provenance::<SourceDisclosure>(&receipt, WorthQuerySourceProvenanceRequest { metadata, diagnostic })` materializes the original source effects with both inspection capabilities admitted for the session principal; `field(path)` returns the effect and value. A disclosure shape field diagnostics do not admit (root path, as for a parent-scoped creation; orbit, component, continuation or live) refuses with `denial.is_unsupported_field_shape()`; read its receipt with `reference_only()` inspection. Declare an action's source disclosure with `#[derive(WorthQueryAction)]`'s `inspection_disclosure = D`. | [Source provenance](../workspaces/worth-query/docs/capabilities/causal-audit-reads.md#explain-what-an-operation-wrote) |
| Find what depends on an entity type | `session.entity_impact(Entity::reference())` lists incoming relations (with their installed reverse-read queries), outgoing relations and every capability/ability-policy dependency, from installed meaning only. | [Impact](../workspaces/worth-query/docs/capabilities/causal-audit-reads.md#find-what-depends-on-an-entity-type-and-what-references-a-record) |
| Read the records referencing one record | `session.referenced_by(intent)`, `referenced_by_governed(intent, access)` or `snapshot.referenced_by(intent)` run an installed reverse query (`root_path(ApplicationQueryRootPath::from(X).reverse(Rel))`) with its full admission; a query that does not read incoming links refuses `NotAnIncomingReference` first. | [Referenced-by](../workspaces/worth-query/docs/capabilities/causal-audit-reads.md#find-what-depends-on-an-entity-type-and-what-references-a-record) |
| Resume a workflow after graceful Home reopen | Open the same Directory, reinstall its workflow spec and signing owner, retain original logical keys, and reacquire the instance through fresh governed `read_original_workflow` disclosure with its original start intent. Definitions, transitions, proposals/coverage, assessment evidence/dependencies, approvals, outputs and captured inputs remain graph records; required approvals remain required. Close between completed steps. The same holds after a kill between steps or mid-step (the running managed computation is cold-released before service, the instance is not cancelled, and each step's effect happens once). | [Durable workflow records](../workspaces/worth-query/docs/foundations/workflows.md#durable-workflow-records-on-a-directory-home) |
| Retain the same workflow assessment original across graceful Home reopen | `WorthQueryWorkflowAssessmentOperation::graceful_handoff` releases actual process cleanup and retains original demand DATA in the existing Home obligation journal. After fresh authentication and governed workflow discovery, the genuine workflow assessment request uses `readmit_operation(program, &original)`; it checks the required occurrence, selected branch, typed source and original membership before ordinary advancement. Refusal preserves the live handoff owner or original DATA. The descriptor grants no authority. This H10 entrance is source preparation pending integrated runtime qualification. | [Assessment handoff owner](../workspaces/worth-query/crates/worth-query-publication/src/application_entry/workflow/assessment/owning/durable.rs) |
| Transition a Home holding workflows | `with_program_transition(...).with_workflow_dispositions(choices)` uses the live-adoption inventory and disposition rules. Opening has no executable target workflow vocabulary, so compatible carriage refuses; `retire_and_cancel_unperformed()` retires definitions and cancels legally unperformed instances. Outstanding approvals/effects/custody require source settlement. Missing/illegal choices refuse before intent; completed dispositions survive successor-only reopen. | [Durable workflow records](../workspaces/worth-query/docs/foundations/workflows.md#durable-workflow-records-on-a-directory-home) |
| Start a fresh episode after a completed workflow | Scope/Preserve body `.succeed_workflow::<Spec, Binding, Role>()`; install `.succession_operation::<Binding, Role>()`, then native `prepare_workflow_succession` / `for_workflow_succession` with the same logical input/key. Preparation accepts the runtime-owned published reference or original pure start descriptor; after checkpoint restore, the latter requires fresh command admission and tracked native lookup. | [Completed-chain succession](../workspaces/worth-query/docs/foundations/workflows.md#completed-chain-succession) |
| Retain the actual outputs of a performed workflow operation | Native guarded settlement records the binding and actual role/entity/posture/reference inventory atomically with the transition; Existing, Created and Retire identities survive audit retention. No additional supplier flag or host write. | [Retained operation correspondence](../workspaces/worth-query/docs/foundations/workflows.md#retained-operation-correspondence) |
| Require succession to continue the selected round or revision | Body `require_predecessor_output::<Binding, SelectedRole, Producer, ProducedRole>()` compares its sealed Preserve/ExactlyOne output with the latest performed occurrence of the declared guarded producer; both roles must name the same entity. Exact replay precedes fresh mismatch refusal. | [Succession output affinity](../workspaces/worth-query/docs/foundations/workflow-succession-output-affinity.md) |
| Run a workflow step that needs no signature | Guarded operation with `workflow_authority required, workflow_requirements ApplicationWorkflowExecutionRequirements::occurrence_only()` in `decl::worth_query_mutation_binding!`; on `AwaitingOperation`, `…for_workflow_operation(&workflow, &required)?.retain_durable_operation::<Program, Action>(&request, program)` then `advance(&fresh_request)`. The source-only workflow binding retains its issued requirement/actor context and records Directory original custody through the current request; construction refusal returns that same binding and custody. Its delivery bound remains `ApplicationSourceCompletion`. | [Build §6.5](build-an-application.md#65-who-may-run-a-guarded-operation), [Workflows: Operations](../workspaces/worth-query/docs/foundations/workflows.md#operations); example `workspaces/worth-query/crates/worth-query-certification/examples/authored_workflow/information.rs` |
| Certify shared and row-local facts without copying their source truth | A native signed creation uses `capture_from_path(ApplicationQueryRootPath, source, snapshot, Subject/AuditContext)` with v3 graph provenance. The existing lifecycle derives source-identity and selection-scoped supersession; `bound_subject_impacts` bounds the union of affected subjects. | [Graph-certified subjects](../workspaces/worth-query/docs/authoring/graph-certified-subjects.md) |
| Own capability delegation or revocation across fresh requests | `request.retain_capability_delegation_in_program(..)` / `retain_capability_revocation_in_program(..)` own original input, key, conditions and principal association. `advance(&fresh_request)` returns progress, same-owner refusal, native completion or terminal custody; `close_with_evidence` discharges cleanup before moving the receipt | [Owning capability commands](../workspaces/worth-query/docs/foundations/workflows.md#owning-capability-commands) |
| Own a guarded workflow effect across fresh requests | Effect-free bound construction refusal returns the original binding; consuming `into_parts()` extracts its original description and requirement beyond the runtime borrow. `WorthQueryWorkflowOperation` retains the original description and issued slot; explicit `advance(&fresh_request)` delegates native unpublished, keyed and dispatch recovery. `accept_owned_operation(completed)` returns the completed owner on refusal and retains it beside successful workflow progression; `close(&fresh_request)` discharges actual cleanup | [Workflow operations](../workspaces/worth-query/docs/foundations/workflows.md#operations), [Bank owning workflow](../workspaces/worth-query-bank-world/crates/bank-server/src/approved_payment_workflow/owning.rs) |
| Use explicit workflow recovery with a held original | Advanced `accept_operation_from_owner`, `accept_recovered_operation_from_owner` and `prepare_workflow_operation_recovery_from_owner` require the actual `WorthQueryApplicationCommitReceipt` as well as the freshly admitted bound request. Recorded original data cannot satisfy that argument. Bank's advanced wrappers require its privately constructed performed operation. Ordinary callers retain the workflow operation itself. | [Workflow owner contract](../workspaces/worth-query/crates/worth-query-host/src/workflow_owner_contract.rs) |
| Inspect a workflow source independently of dispatch recovery | `WorthQueryWorkflowOperation::inspect_source(&fresh_request)` freshly admits the original binding and resolves native custody, then borrows its retained source evidence with `Committed`, `DispatchPending` or `ExternallySettled` posture. No recovery handle is minted and no delivery, settlement or cleanup occurs. `SourceEvidenceUnavailable` means completion has not been established, not that no effect happened. | [Source inspection](../workspaces/worth-query/docs/foundations/workflows.md#inspect-source-without-advancing-dispatch) |
| Own a separate workflow assessment observation | `into_assessment_demand(..)?.controls(controls).retain_operation(program)` transfers the actual admitted demand. `advance(&fresh_request)` obtains fresh disclosure; `close(&fresh_request)` releases failed producer cleanup and observer interest while preserving custody on refusal | [Assessments](../workspaces/worth-query/docs/foundations/workflows.md#assessments) |
| Run a workflow step that needs a signature | An `approval::<Capability>(id)` node wired with `approval_authority(&approval, &operation)`; declare `ApplicationWorkflowExecutionRequirements::requiring_approval::<Cap>()` to make it mandatory; sign with `prepare_workflow_approval(..)` and a fresh authentication event. For a compiled signed body on that approval control, use `prepare_workflow_approval_with_body(..)` to co-publish its attestation and approval under one event; exact settled replay needs no new event. Its evidence join accepts one or more distinct assessment inputs; empty applicable evidence never grants approval. | [Workflows: Approvals](../workspaces/worth-query/docs/foundations/workflows.md#approvals), [Approval with attestation](../workspaces/worth-query/docs/authoring/signed-operation-creations.md#one-approval-action-with-a-business-attestation) |
| Prepare and publish an actual mutation | `OperationHandler::decide` / `prepare_decision` reads through `DecisionReader` and carries typed targets, owned keys and prepared values in its `Decision`; `build_candidate` consumes them through `CandidateWriter`. `WorthQueryApplicationAttemptDenial` and `WorthQueryInvariantProjectionTraversalDenial` convert into `HandlerExecutionDenial` via `From`, `Result<T, E>` (for `E: Into<HandlerExecutionDenial>`) converts into `HandlerResult<T, D>`, and `OperationHandler::declared_durable_capabilities` defaults to `Some(&[])` for ordinary relational handlers while still requiring explicit declaration for external emission/dispatch/inbound contracts. The framework opens the effect program directly and preserves checked sizes, cancellation, fallible growth, invariant validation and atomic commit. | [Build: prepared decisions and typed effects](build-an-application.md#prepared-decisions-and-typed-effects) |
| Check the runtime affinity of a stored entity reference in a handler | `reader.reader().runtime_instance_id()` describes the actual Native runtime owning the operation projection. Compare it before entity coordinates, then check the admitted scope's full identity and observed target membership. The opaque reader access retains its decision-reuse restriction; the value grants no authority. | [Build: prepared decisions and typed effects](build-an-application.md#prepared-decisions-and-typed-effects) |
| Execute a stored typed edit with independent mutation permission | Construct the ordinary installed source-completion action, then `advance` it with fresh request authority. A retained owner's `assess_current_authorization` uses its declared admission mode. Raw requests use `assess_current_authorization` for conventional policy or `assess_current_capability_authorization` for capability admission. These observations grant no later execution authority. For staged edits, assess on the source and construct the execution owner on the exact candidate branch. Installed commit-boundary invariants enforce value limits; retain the exact `Progress`, `Refused`, `Completed` or `Terminal` owner for retry or lawful close. | [Build: execute a stored typed edit](build-an-application.md#execute-a-stored-typed-edit) |
| Delete an authored entity | Declare the entity read and delete grant; observe `reader.entity(&identity, Entity::reference())`, carry its mutation target into the candidate, then delete and bind its actual Retire output role. | [Build: prepared decisions and typed effects](build-an-application.md#prepared-decisions-and-typed-effects), [Compiled handler](../workspaces/worth-query/crates/worth-query-testkit-certification-correction/src/certification/application_graph/correction/model/source_output_handlers.rs) |
| Publish typed fields, links and emissions | Use the original `CandidateWriter` under the operation's declared create/write/relation/`OperationEmits` authority, then bind its actual fixed output roles or family members. Payload validation and output cardinality remain enforced. | [Build: mutation bindings](build-an-application.md#52-mutations-intent-binding-handler) |
| Act on time or a signal | A conditional operation: `.conditional_operation::<Op>()` on the feature spec, `host::worth_query_conditional_node!`, and a host-supplied predicate and named clock | [Build §3.2](build-an-application.md#32-attach-actions-to-features), [Conditional installed operations](../workspaces/worth-query/docs/domain-capabilities/conditional-installed-operations.md) |
| Resume a retained temporal decision after directory reopen | Install authored providers through the ordinary contribution. Inspect `conditional_decision_obligations()`, supply fresh clocks/providers and retry through the selected `conditional_clock(...).observe(...)` door. Cleanup requires recorded live release and ordinary `discharge_managed_cleanup(...)`; resources and clock leases are reacquired. | [Directory temporal custody](../workspaces/worth-query/docs/domain-capabilities/conditional-installed-operations.md#directory-close-and-reopen) |
| Complete work from an external system | An installed inbound source: `runtime.inbound_occurrences().receive(source, bytes, scope).execute()` (`host::application_entry::WorthQueryApplicationInboundOccurrencesExt`); in a workflow, `await_inbound::<Effect>(..)` | [Aftermath: authenticated inbound completion](../workspaces/worth-query/docs/execution/application-aftermath-and-recovery.md#authenticated-inbound-completion), [Workflows: waiting for an inbound completion](../workspaces/worth-query/docs/foundations/workflows.md#waiting-for-an-inbound-completion) |
| Apply an authorized domain mutation when a signed inbound occurrence completes | Declare `on_complete_operation::<Op>()` on the originating operation and use `runtime.inbound_occurrences().install_with_completion(..)` to map authenticated claims to an authenticated principal, mutation intent and key | `decl::application_schema`, `host::application_entry` | The ordinary mutation handler and its invariants produce the edit. Query stages the completion marker and message-scoped idempotency in the same World publication. A duplicate can report completion only after that publication lands. |
| Schedule inbound custody eviction | After bounded `inbound.maintain(..)`, take the next wake from `inbound.next_wake(..)` in `host::application_entry`. Bank World schedules the earlier of the estate and payment deadlines directly on Query's monotonic clock. | [Authenticated inbound completion](../workspaces/worth-query/docs/execution/application-aftermath-and-recovery.md#authenticated-inbound-completion) |
| Survive a restart | Gracefully close the owning Home, then open the same `Directory(path)` in a fresh process under current installation and fresh authentication. Home readmission preserves original occurrences and custody without replaying initialization or business handlers. A close refusal retains the actual Home and lease for `try_close`. MemoryOnly has no restart guarantee. Reopen after a process kill recovers Track C1–C3 cases (full adversarial-oracle and Tier-3 certification runs in Track C4 / Landing 3). | [Initialize and reopen](build-an-application.md#initialize-once-then-reopen-the-same-directory), [Directory close](../workspaces/worth-query/crates/worth-query-host/README.md#close-a-directory-home) |
| Close a Home with installed signing owners | `home.close(&request)` consumes the intact signing registry with its original Query owner. A runtime alias refuses `Busy(ProgramRuntime)`; refusal/resume keeps the registry. Final supplier destruction waits for `closed.reclaim()` or abandonment, and external authentication owners are not revoked. | [Directory Home close](../workspaces/worth-query/crates/worth-query-host/README.md#close-a-directory-home) |
| Discard a development Home | `host::discard_home(host::WorthQueryApplicationHomeLocation::Directory(path))` destroys the Home under Store's mutation lease. Close the owning Home first; a held lease returns `WorthQueryApplicationHomeDiscardDenial::MutationOwnerContended`. Retry interrupted disposal explicitly; a tombstone fences opening with `DiscardPending`. The next open initializes a new Home. | [Host disposal contract](../workspaces/worth-query/crates/worth-query-host/README.md#close-a-directory-home) |
| Configure workflow dispositions for a Home program transition | After `with_program_transition`, call `.with_workflow_dispositions(choices)`. Shared adoption admission governs retirement/cancellation; canonical ending provenance comes from the checked durable Home owner. Missing choices refuse nonempty inventory and explicit absent choices refuse even empty inventory. | [Home transition workflow](../workspaces/worth-query/crates/worth-query-host/README.md#development-workflow-with-program-transitions) |
| Open a Directory Home with declared components | Install the real Relational, Signal and Bridge components through the ordinary Home request. Reopening readmits original producer/output demands, workflow and source custody; stale derived output regenerates on demand under the original owner. Reacquire process-local resources and authority. Track-C crash and retirement qualification remains pending. | [Directory contract](../workspaces/worth-query/crates/worth-query-host/README.md#directory-installation-and-graceful-continuation) |
| Supply trusted authorization time to a Home | `WorthQueryApplicationHomeRequest::with_authorization_time_source(source)` carries the same trusted clock contract through MemoryOnly, fresh Directory and Directory reopen. A fresh Home samples once for its seed. Reopen installs the sampler for future decisions. Capability decisions preserve `TrustedTimeUnavailable`. | [Host trusted time](../workspaces/worth-query/crates/worth-query-host/README.md#directory-installation-and-graceful-continuation) |
| Prepare an issued provider-session grant on its receiving application | `runtime.prepare_provider_session_grant(&phase, grant, receiver)` supplies the installed provider and actual Home witness. Stale and foreign grants refuse before the lazy receiver constructs any run, reads or supplier work. A current receiver must carry the exact original plan and provider. | [Host session preparation](../workspaces/worth-query/crates/worth-query-host/README.md#writer-contention-and-incarnation) |
| Retire unused program support across graceful reopen | `home.runtime().retire_program_support(&execution, &revision)` acknowledges durable Retired status. Keep that revision rostered on reopen; `supported_program::<P>()` stays unavailable and repeated retirement returns `AlreadyRetired`. Live branches, interpretations and mandatory custody refuse retirement. | [Directory support retirement](../workspaces/worth-query/docs/foundations/programs-and-adoption.md#directory-support-retirement) |
| Work on a branch or move it to a new program under its declared capability | `runtime.branches().fork(runtime.current_world()).components(..).create(&phase)`; `request(..).on_branch(branch)`; `.programs()` then `compare(&target)`, `adopt(&requirements)?.prepare(max)`, `programs.publish(prepared)`; `.workflow(WorthQueryWorkflowDispositions::retire_and_cancel_unperformed())` explicitly retires definitions and cancels only legal unperformed instances under the admitted adoption principal | [Branches](../workspaces/worth-query/docs/foundations/branches-and-previews.md#application-product-branches-host), [Build §7](build-an-application.md#7-adopt-a-new-program-on-a-branch) |
| Resume a stopped branch-set adoption after graceful reopen | `begin_resume(runtime, &scope)` acknowledges its journal custody. Reopen and use `runtime.readmit_stopped_branch_set_adoptions(&phase)`, issue exact ordered coverage for the returned remainder, then ordinary `programs().resume`. Historical prefix commits remain descriptive and are never executed again. `stopped.cancel(runtime, &scope)` acknowledges discharge; refusals return the stopped owner. | [Resume a branch set](../workspaces/worth-query/docs/foundations/programs-and-adoption.md#resume-cancel-and-recover-a-branch-set) |
| Discover the product branches admitted by the current Home | Inside `runtime.with_host_advancement`, call `runtime.branches().inventory(&phase)` and iterate the returned `WorthQueryProductBranchInventory`. It retains the actual request-funded World membership observation and supplies fresh selectors after reopen. Select a branch normally for later domain work; drop the inventory before closing the Home. A foreign phase returns `WorthQueryProductBranchInventoryDenial::ForeignPhase`. | [Derived recovery](build-an-application.md#current-durable-home-composition-boundary), [Branch inventory](../workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branches/inventory.rs) |
| Run isolated transaction steps on a fork | `runtime.branches().fork(head).components(..).create(&phase)`, then `request(..).on_branch(fork)`. The application's model-state owner selects the branch for subsequent requests; `runtime.on_branch(discarded).close(&phase)` retires discarded branches. | [Branches](../workspaces/worth-query/docs/foundations/branches-and-previews.md#application-product-branches-host) |
| Retry retired application product cleanup under a fresh admitted request | Keep the `WorthQueryApplicationProductBranchCleanup` from `OwnerCleanupPending`. Use `cleanup.retry_with_scope(scope)` for a new advancement under installed Home funding. Inside an active advancement, use `cleanup.retry_in_advancement(&phase)`. Foreign or interrupted phases return the same cleanup owner; retained readers may still refuse. Release those readers and retry that owner. Keep the actual completed receipt even if the outer request later stops. | [Build: retired cleanup](build-an-application.md#register-attempts-on-a-stable-product), [Compiled control and release court](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/proposal_acceptance/courts/acceptance/disposal.rs) |
| Fork the exact source already selected by the application | Pass the owned selection to `runtime.branches().fork_expected(selected)`, choose components, then `create(&phase)`. Keep the returned candidate and use `candidate.branch()` for ordinary requests. Adopt with `candidate.adopt(&mut model.head, &phase)` while the exact source remains current, or discard with `candidate.close(&phase)`. Refusals retain the candidate and typed denial. Close the previous branch separately after adoption. | [Fork from an admitted selection](../workspaces/worth-query/docs/foundations/branches-and-previews.md#fork-from-an-admitted-selection) |
| Continue a retained branch creation | Use `runtime.branches().continue_expected(recovery, &phase)` for a live expected-source fork. A performed continuation owns the candidate and the exact source selection required for guarded adoption. For an ordinary fork, use `recovery.continue_in_advancement(&phase)`. Inspect the returned recovery on refusal. `Busy` can mean the Store worker is still publishing. Keep the same owner and retry under a fresh phase after allowing the worker to progress. `ReopenRequired` retains the original for Home recovery and stops live retries. | [Expected-source continuation](../workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branches/expected_source/continuation.rs), [Branch creation recovery](../workspaces/worth-query/crates/worth-query-execution-runtime/src/basis/product_branch/creation_recovery/continuation.rs) |
| Retain receipt evidence without pinning physical publication history | `receipt.descriptive_copy()` preserves original commit, intent and terminal evidence with identity-only publication custody. It carries no performed-change witness or full product basis. Ordinary `Clone` continues to retain publication custody; describing a copy does not retire the source or release a sibling holder. | [Receipt evidence API](../workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/application_attempt/compare_and_commit/commit_receipt/description.rs) |
| Store an expected basis and freshly select it | Serialize `selected.describe_basis()` as ordinary application data. After a fresh ordinary READ of that record, deserialize `WorthQueryExpectedProductBasisDescription` and call `runtime.branches().select_expected(&description, &phase)`. World and Native admit the original exact current basis; stale, retired, foreign and unsupported descriptions refuse. The data retains no lease and grants no READ or mutation permission. Consume the returned selection with `fork_expected`. | [Stored expected basis](../workspaces/worth-query/docs/foundations/branches-and-previews.md#store-an-expected-basis-and-select-it-again) |
| Record typed comparison data without moving the model basis | Create a separately owned storage branch with `parts.fork_relational()`. Write and read records through ordinary requests on that branch, with a canonical declared field codec for structured values. Retain its branch owner for explicit close. | [Storage and typed records](../workspaces/worth-query/docs/foundations/branches-and-previews.md#store-an-expected-basis-and-select-it-again) |
| Bind a complete ordered attempt before checking its basis again | An ordinary registration action on a stable storage product gives native equivalent-outcome/intent-drift handling for the full selected input. Keep the original loaded meaning and issuing product, then freshly admit proposal/model/result READ and exact frozen mutation authorization before protected lookup. Registration grants no adoption authority. | [Build: register attempts on a stable product](build-an-application.md#register-attempts-on-a-stable-product) |
| Record and disclose an application's performed result | Keep weak canonical result data separate from a recording command constructible through actual sealed adoption custody. Observe genuine claim/result correspondence and complete absence in the mutation handler; read cached data through current governed policy. Preserve actual Fresh/Recovered provenance. | [Build: record an actual adoption result](build-an-application.md#record-an-actual-adoption-result) |
| Own Bank HTTP mutation and correction custody | Create/resume/read/close commands retain native operations across requests. Money actions supply retained activity reads; estate freeze, recorded restoration and capability revocation supply receipt completion. Retain `BankHttpMutationContinuation` before activating the listener; fresh authenticated commands advance and close each original owner | [Owning HTTP mutations](../workspaces/worth-query-bank-world/docs/http-owning-money.md), [Recorded estate restoration](../workspaces/worth-query-bank-world/docs/http-owning-money.md#correcting-an-estate-freeze), [Bank consumer contract](../workspaces/worth-query-bank-world/docs/public-consumer-contract.md) |
| Own plain Bank account, access or payment mutation | Bank builders for personal/business account creation, access grant/revocation, initiation and either rejection form use `retain_operation()` and native SourceCompletion; supply fresh authority to each `advance` and `close`. Fresh results and recovered receipt evidence remain distinct | [Bank owning completion guidance](../workspaces/worth-query-bank-world/docs/public-consumer-contract.md#own-account-access-and-payment-completion) |
| Own Bank estate source or retained funding/reversal | Typed Bank mutation builders use exact declared SourceCompletion or existing RetainedCommit; `close_with_evidence` transfers original completion only after native cleanup | [Bank source and publication handoff](../workspaces/worth-query-bank-world/docs/public-consumer-contract.md#own-estate-sources-funding-reversal-and-deployment-revocation) |
| Retain Bank HTTP native cleanup and business evidence | The mutation continuation retains actual cleanup and closed source/capability owners. `release_cleanup` retries physical release on the owning thread. Local `take_released_cleanup` and `prepare_closed_mutation_handoff` transfer their entire native evidence with the installed runtime; a lost handoff restores exact custody. | [HTTP cleanup custody](../workspaces/worth-query-bank-world/docs/http-owning-money.md#estate-effects-and-native-cleanup-custody) |
| Issue or revoke Bank program deployment permission | Explicit `BankProgramDeploymentGrantSeed::for_program::<Source>(..)` in `BankWorldSeed`; recorded issuer calls `revoke_program_deployment_grant(..)` | [Build §7.1](build-an-application.md#71-the-call-chain) |
| Read current data | `request(..).query(intent).execute()`; exact reads with `retain_current_read()` and `at(&observation)`; live reads with `query(intent).subscribe(..)` | [Host README: ordinary typed query entry](../workspaces/worth-query/crates/worth-query-host/README.md#ordinary-typed-query-entry), [Host README: output demand and live reads](../workspaces/worth-query/crates/worth-query-host/README.md#output-demand-exact-observation-and-live-reads) |
| Read governed data at a retained observation | `request.retain_current_read()`, then `request.at(&observation).query(intent).execute_governed(capability, operation, input)`. Data stays at the observation; principal, capability and READ admission use current authority on the requested branch. Describe the same observation with `select_on(&phase, runtime)?.describe_basis()` after admission. | [Governed reads at one observation](build-an-application.md#read-governed-data-at-one-observation) |
| Read the original workflow instance at a retained observation | `request.at(&observation).read_original_workflow::<Spec, SubjectRead, AuditRead>(workflow.vocabulary(), &original_intent, subject_input, audit_input)` uses fresh installed read bindings before lookup. `Live`, `Historical` and authorized `Missing` retain exact basis data; audit is independently admitted and otherwise explicitly withheld. An ended instance's audit preserves its `WorkflowEndingActorProvenance` (principal or durable Home/World owner identity), without granting command authority. | [Governed original-intent reads](../workspaces/worth-query/docs/foundations/workflows.md#governed-original-intent-reads), [Recorded actors](../workspaces/worth-query/docs/foundations/workflows.md#recorded-workflow-actors) |
| Reacquire a subject's workflow instances, including atomically born ones | `request.at(&data).read_workflow_instances::<Spec, SubjectRead>(vocabulary, &target, subject_input, WorthQueryWorkflowReadExtent::Subject, width, indexes, after)` freshly admits the installed subject rule, then pages the subject's coordinate-recorded instances followed by its relation-recorded birth (`prepare_workflow_birth`) at the same basis. A live entry carries a fresh `PublishedWorkflowInstanceRef` pinned to its own revision, so no birth receipt is needed after Home reopen or supersession. | [Workflow-enrolled creations](../workspaces/worth-query/docs/authoring/workflow-enrolled-creations.md#inspection-and-debugging) |
| Read bounded workflow history and reacquire proposal references | `request.at(&data).read_workflow_history::<Spec, SubjectRead, AuditRead>(vocabulary, target, subject_input, audit_input, width, indexes, after)` returns exact-basis pages with independently withheld audit. `subscribe_workflow_history` / `poll_workflow_history` use native envelope dependency marks and fresh disclosure. | [Retained history](../workspaces/worth-query/docs/foundations/workflows.md#retained-proposal-and-approval-history) |
| Read one workflow definition's metadata | Retained `discover_workflow_definition` with explicit typed `ApplicationWorkflowDefinitionReadTarget` and the separately installed `DefinitionMetadata` binding; fresh admission precedes selected-index lookup. | [Governed definition metadata](../workspaces/worth-query/docs/foundations/workflows.md#discover-and-retire-definitions) |
| Retry committed discovered-source retention | Ordinary `advance` retains and retries the native owner. For deliberate native control, retain the opaque `WorthQueryDiscoveredOutputRetentionFailure`; use a fresh original `advanced()` native request's `retry_discovered_output_retention(failure, application)`. Refusal returns the original owner; success promotes its actual carrier before starting native outputs | [Committed discovered retention](../workspaces/worth-query/docs/execution/application-aftermath-and-recovery.md#committed-discovered-retention) |
| Retain an application preview through readmission | `runtime.begin_preview(&phase, &observation, request)` then `preview.readmit(&phase, &runtime)`. A refused readmission returns the original owner. `readmitted.promote()` returns `FinishedBridgePreviewSession`. Either phase can discard its retained preview. | [Preview custody](build-an-application.md#56-retain-preview-custody-across-refusal) |
| Own a complete no-source output tree | `request.demand(original).controls(controls).retain_program_outputs::<Program, Root>(&program)` retains the actual installed full tree. Owned construction refusal supports fresh `retry` without replacing an issued basis. `advance` returns pending/refused/settled/terminal custody. Settled `read_current` checks all original outputs and discovery before reading at the same native observation and phase. Every phase can `close`; an owned close refusal supports `retry_close`, including after source supersession. Native unpublished and uncertain obligations remain owned; close delegates lawful original native cleanup/recovery and otherwise refuses | [Complete no-source trees](build-an-application.md#55-own-a-complete-no-source-output-tree) |
| Close original complete output custody before fresh final delivery | Settled Fixed and complete no-source parents expose `close_for_delivery(&fresh_request)`. Actual native cleanup/interest close precedes sealed `WorthQueryClosedFixedDelivery` or `WorthQueryClosedProgramOutputDelivery`. Their existing-shape `deliver_current`/`read_current` methods validate the original full tree and installed meaning at a fresh native observation. To show several closed carriers current at one common basis, each no-projection Fixed and no-source carrier's `deliver_current_at(&request.at(&observation))` runs that same installed-action or selected-root gate and full lineage at the caller's observation. Fixed close refusal returns the same parent; no-source `WorthQueryProgramOutputDeliveryCloseRefusal` supports close-only `retry_close` | [Delivery after native close](build-an-application.md#delivery-after-native-close), Host `closed_delivery_contract` construction/phase/shape family |
| Retain complete read-tree qualification at a pinned observation | After native close, `WorthQueryClosedProgramOutputDelivery::qualify_at(&request.at(&observation))` checks the selected typed root and all original outputs/discovery once at that exact basis. `WorthQueryCompletedReadOutputs` retains original read-source provenance, root posture and the qualified common output basis, including receiptless reuse. It grants no query or mutation authority; drop facts and carriers to release readonly history | [Delivery after native close](build-an-application.md#delivery-after-native-close) |
| Qualify the original read tree's endpoint | `WorthQueryClosedProgramOutputDelivery::qualify_original(&request)` derives the endpoint from canonical World publication continuity and an actual original retained endpoint read, then checks the selected typed root and complete original output/discovery set. `WorthQueryCompletedOriginalReadOutputs` keeps genuine source, root and endpoint custody distinct. Later unrelated head movement is never captured as the endpoint; a disconnected prefix cannot stand in for a qualified complete tree. Receiptless reuse can keep the endpoint at the source | [Delivery after native close](build-an-application.md#delivery-after-native-close) |
| Dispose of an original complete tree inside a runtime phase | Live, terminal and construction-refused read-tree owners expose `close_in_advancement(&phase)`; settled owners also expose `close_for_delivery_in_advancement`. Close-only refusals support `retry_close_in_advancement`. The original runtime's live phase suffices without an application request, payload READ, or nested advancement. Refusal retains the exact original native remainder; a closed delivery keeps readonly pins until dropped | [Delivery after native close](build-an-application.md#delivery-after-native-close) |
| Inspect original root output roles without a producer receipt | `host::application_entry::WorthQueryApplicationProgramOutputSettlement::root_settlement()` borrows the actual immutable root demand settlement; use its `outputs_of::<Contract>()` typed correspondence even when `root_receipt()` is `None`. Parent operation retains all tree/close custody; this root-only evidence does not establish fresh complete-tree currentness | [Original root output evidence](build-an-application.md#original-root-output-evidence) |
| Resume an original required output source after graceful reopen | Recover its keyed source as `RecoveredCommitted`, then call `request.advanced().recover_required_outputs` or `recover_discovered_outputs` with that recovered receipt. Query joins acknowledged source and demand records to actual World history and fresh caller authority; completion stays discharged on the next reopen. A prior live receipt does not cross incarnations. Same-build accepted output is verified before reuse; changed-build output regenerates only on demand. | [Build identity](build-an-application.md#application-build-identity), [Programs and adoption](../workspaces/worth-query/docs/foundations/programs-and-adoption.md#directory-support-retirement) |
| Poll cancellation/deadline in a decision handler | `DecisionReader::checkpoint()` polls the real request. Preparation retains its first failure and refuses before candidate authoring even if caught. Successful polls preserve completed-decision input-reuse eligibility under the existing producer/context contract. | [Build §5.1](build-an-application.md#51-who-is-asking-principal-and-request-scope) |
| Bind a derived collection to checked computation | `ApplicationDerivedCollection` requires `Computation` and `Completeness`; declare the computation beside the collection and install with `setup.derived_collection::<Feature, Collection, _>(owner)`. The owner's output and stop types must match the completeness contract. Initial/Create and Preserve/Preserve producers may share that installed owner and operation with a common no-intent input: implement `ApplicationMutationInputScope<Schema, Binding>` for each selected mutation binding. Ordinary intent inputs delegate their existing single-binding scope. Scope selection grants no execution authority. Complete installed operation/workflow-stage target coverage is checked before initialization, separately from exact per-binding route inventory; `installed_conditional_targets_for_schema` exposes read-only full locations, and conditional declarations use `in_workflow_stage` for stage selection. Missing or misbound installation refuses before bootstrap effects; the existing keyed computation checks its completed value before publication. Native partition reuse selects retained facts from the exact settlement frontier and consumes validation at the same pinned reader snapshot; applications provide no dirty hints. Unaccounted walk/orbit computations can carry unchanged partitions after freshly observing every retained structural body under the current read admission; moved readers rerun. Orbit facts still require full fact verification and projected completion. Qualified walk-only producers can reuse native custody with projected fallback. Accounted structural reads have no pre-read work bound and remain `Full(ObservationOverBudget)`. Structural reuse rereads retained bodies and makes no proportional-cost or speed claim. Successful native reduction retains its Execution-owned run; a fresh descendant request advances only changed inputs and actual removals, sharing unchanged native results and fitting cost ranges. Fixed-membership tree updates need no full shape plan or deletion scan. Execution owns first-stop and tight-prefix charging; applications cannot supply a result handle or checkpoint tape. Context-sensitive or nested kernels execute rather than retaining unsupported custody. Fixed membership with unchanged keys also carries checked reader-call ranges and immutable item/call bounds; ordinary preflight/charges and exact reached-entity scope still apply. Qualified native postcommit rebase consumes paired original/postcondition custody, the complete snapshot-aligned frontier and actual candidate touches; fresh suffixes and changed leaf sizing remain charged. Missing association or continuity reconstructs in full. Qualified completed original physical reads share checked locator/effect routing through a genuinely fresh registered session. Both comparisons retain native source and registration checks; changed or unqualified source uses funded full original-fact comparison. Principal and source-role observations remain individual. Posting registration and membership processing remain separate obligations; key/membership changes retain full preparation. | [Build §3.6](build-an-application.md#36-declare-and-install-a-partitioned-managed-computation) |
| Inspect original producer publication or admission stops | Borrow the native demand denial inside the original advance result. `publication_companion_stop()` identifies a commit resource stop; `producer_admission_stop()` identifies native preparation/readmission stops, including structural causes. Both retain the original `host::primary_graph::CompanionPreflightStop` and supplied quote. `output_verification_capacity_stop()` retains the original `VerificationCapacityStop` for output verification, including precommit consumed edges and preparation/readmission: the meter stop, scratch-size overflow or allocation refusal remains distinct. Demand capacity evidence may overlap producer admission; the commit getter specifically identifies precommit verification. All three `None` leaves the cause unknown. Keep the original operation/cleanup custody | [Producer publication diagnostics](build-an-application.md#producer-publication-diagnostics), [Host borrowing example](../workspaces/worth-query/crates/worth-query-host/src/facade.rs) |
| Inspect and discharge a Directory Home's recorded application cleanup | Inspect `home.runtime().runtime().managed_cleanup_obligations()`. The original native cleanup owner records its actual resource release through `retry_in_advancement`; after reopen, `discharge_managed_cleanup(&phase, identity)` removes only that logical obligation. An absent release or inconsistent cleanup remains typed and refuses discharge. Business outcome and original-key recovery stay with World. | [Host cleanup handoff](../workspaces/worth-query/crates/worth-query-host/README.md#recorded-cleanup-at-the-home-handoff) |
| Produce derived or computed outputs | Feature spec `provides::<Port>()`, `derived_artifact`, `managed_computation`; demand with `request.demand(demand).controls(controls).start()`. The handle or retained continuation owns actual failed producer cleanup; `release_managed_cleanup(&fresh_request)` on the handle releases it without output settlement. Diagnostic denial clones carry no cleanup authority | [Build §3.4](build-an-application.md#34-ports-connections-and-the-output-graph), [Build §3.6](build-an-application.md#36-declare-and-install-a-partitioned-managed-computation) |
| Adopt an executed producer completion that applies no change (under qualification) | Native judges the actual producer body against its exact current publication before the real receipt writer's publication-only appendix. An unchanged completion retains its publication with fresh Query Ready support and no Native commit or new receipt. Subsequent demand certification uses the existing currentness owner. Cold association uses Native custody readmission and its live issuer seal. Invariant failures retain `publication_readmission_stop()`, `publication_cell_registration_stop()` and `publication_companion_stop()` causes; a denied readmission does not authorize reuse. | [CP2a adoption plan](../plans/WORTH-query/p5-cp2-continuation-plan.md) |
| Produce from authentic sources and declare artifact lifecycle | `WorthQueryApplicationProducerProvider` supplies semantic identity, operation input and idempotency from the original source, and declares its typed domain denial value. `ApplicationDerivedArtifact` declares output/locality, retention, succession, required posture, producer, dependencies, reuse and stopped outcome. The installed mutation path enforces source/currentness and publication contracts. | [Producer source and publication](build-an-application.md#producer-source-and-publication) |
| Reverse a business change | Declare a domain action with its required source, authorization and effects, then execute it through the ordinary owning request path. | [Owning actions](build-an-application.md#53-execute-through-the-program) |

Platform support-obligation readmission joins each original-interpretation row
to its protected World open and exact program revision. The count remains
retained for Open, Published and Continued originals. A recorded Released
original supplies a terminal candidate; the funded journal owner acknowledges
its release before changing the count. Missing originals and mismatched revisions
refuse with typed outcomes. Correction material admission remains a separate gate.
Query's retained candidate and Source types can make a deeply composed entry
crate exceed Rust's default auto-trait recursion depth, even without declaring a
coupled producer. `observable_workflow` uses `#![recursion_limit = "256"]`, the
retained setting for its concrete entry graph. This is not a newly qualified
minimum. This compiler limit is separate from runtime cascade and request work
bounds. Other entry crates may need a limit appropriate to their concrete types.


Use the committed construction and explicit cold-refusal contract above.
Structural candidate Source loans do not grant scalar or managed-index reads.
Declare an invariant's managed Source requirement separately: supported scalar
and direct-endpoint Sources use the same maintained resource through committed
DecisionReader and candidate invariant reads. Optional parent-aspect result fields
are not supported by maintained Sources. Unsupported projection, predicate
and ordering shapes return `UnsupportedInvariantSource` at installation. See
[maintained Source authoring](build-an-application.md#maintain-a-provider-source-for-an-invariant).
Native `ForkExact` creates a branch-specific managed Source association while
sharing immutable material; `ReuseExact` reads its actual selected component.
Sibling edits remain isolated, and cross-branch Source expectations refuse
before provider execution.
Use the freshly admitted Parent's `evict_index(&handle)` (or its governed/approved
variant) for selected maintained cache cleanup. Cold content returns typed
`RootUnavailable`; admitted candidate reconstruction preserves unchanged Source
conditions. Retained historical images remain valid shares. The request-free
handle eviction retains `InvariantOwned`; fresh `rebuild_index(&handle)` refills
the selected maintained Native cache after independent Source READ and provider
purpose admission. Cancellation before install preserves the previous cache; an intervening
cache edit refuses the stale build. `ReuseExact` rebuilds its selected older
component while newer main and fork material remain unchanged. The explicit cold
lane pays for the ordinary Source query plus Native occurrence projection.
After its Native component deletion completes, closing the owning product
retires its live Source lookup; an existing
`ReuseExact` alias can still read, evict and refill its retained selected image.
Retained immutable custody does not permit fresh Native branch admission or writes.
For default `Refuse`, fresh unpublished bootstrap explicitly calls
`graph.initialize_managed_index::<Index>(phase)` for new scopes in its next seed
attempt. Normal rules still judge it; selection is consumed even by an empty
(refused) or unrelated batch. Installed/recovered runtime cannot borrow that
permission, and ordinary new/cold scopes keep their declared refusal.
A retained logical Source during
generated-output suspension does not make a current public physical read Ready.
The generated Catalog prefix journey uses actual producer/reconstruction custody:
logical rules preserve suspended rows, an exact manifest cannot bypass the
reconstructed proposed-domain check, and valid restoration serves fresh reads.
Current custody distinguishes an unavailable basis slot from storage damage.
Rematerialization resolves restored entity kinds and incident relation endpoints
from the unpublished after-image, including when publication custody storage is
installed. Missing live metadata and genuinely missing slots still refuse.

Exact authoritative-record correspondence can share the selected suspended
Source payload without provider construction or maintenance, while publication
mints a fresh available association. Any authoritative field difference declines
this conservative proof and uses the declared cold policy. Original-request
cancellation after a real rule query returns suspension custody for retry.
Its generated geometry counterpart declares the Edge and both Vertex roles in
one real output publication, reconstructs actual endpoint relations and both
memberships, and rejects B's third enclosure. Exact geometry restoration performs
no build/update. Original suspension cancellation retains the available basis and
fresh physical reads; `execution_control_stop()` exposes the typed stop while
preserving the owning Native preparation denial.
Generated cold-B coverage evicts a previously attached B and closes its public
registration. Cold construction cancellation leaves it cold; retry builds it
before either rule. Fresh pinned ordinary Source queries keep current principal
admission: they refuse during suspension, then read the original endpoint after
a changed lawful restoration. Retained managed Parent mode remains unsupported;
old data cannot supply fresh security or select a current managed root.
Generated suspension and restoration also qualify real Native-ahead/World-pending
recovery. Live publication preserves typed activation exclusion. After its actual
unpublished carrier returns, fresh reads select the predecessor World image;
cancelled continuation returns custody and fresh continuation adopts the settled
Native image with no provider/rule replay. This is pending recovery evidence,
not competing-winner interference or crash persistence.
The existing unpublished application's `attempt_identity()` and
`native_semantic_result()` expose its original World correlation and retained
Native meaning when available. These borrowed observations grant no publication,
release or replay authority; retain the original owning recovery posture.
See the
[current limits](build-an-application.md#prepare-candidate-structural-source-changes)
and [Native audience](../workspaces/worth-query/docs/modeling/schema-validation.md).

For managed or partitioned handler computation, use the installed
`decision_plan` entrance described in [Build §3.6](build-an-application.md#36-declare-and-install-a-partitioned-managed-computation).
It owns prepare/compute/complete and propagates the original typed failures.
Use `checkpoint.poll()` for request controls and
`HandlerResult::from_result`/`into_result` with `HandlerFailure<Domain>` to
propagate failures. Supply domain inputs, partition keys and computed values;
return the completed decision to the installed handler lifecycle.

Action metadata retains its existing capability scope: locality/change and
delivery belong to the exact occurrence; correspondence lookup is binding-type
scoped; rule/provider lookup is operation-type plus rule/provider-type scoped.
Use the installed evaluator for guidance and submission enforcement. Resolve
external values and admit their provider revisions before passing them to the
authorized source action.

Deliberately specialized native declarations use `.native_action::<Binding>()`
and the same optional clauses followed by `.finish_action()`. Declare delivery
for product mutations. For a concrete binding issued
only by an installed conditional, use `.conditional_native_action::<Binding>()`
and `.finish_action()` (DSL `conditional_native_action(Binding) {};`). It carries
binding membership with conditional ownership;
installation still checks the exact conditional operation set and real binding,
handler and producer contracts. Configure initial workflow
vocabulary before cloning runtime handles or retaining operations. A refused
`retain_workflow_spec` preserves runtime, installed spec and signing owner in
`WorthQueryWorkflowRuntimeBindingRefusal::into_parts()`; refused
`support_workflow_spec` returns the original spec with its denial.
`WorthQueryWorkflowApplicationRuntime::close_conditional_runtime(&mut self)`
delegates native close while retaining the configured wrapper and its installed
workflow/signing companions on refusal. Close the actual operation owners and
retry the same wrapper.

Before disclosing retained SourceOnly status, active, completed and terminal
owners expose `assess_current_authorization(&fresh_request)`. It checks the exact
installed action through the binding-selected conventional/capability owner,
using frozen input and original workflow context without staging, claiming a key
or advancing custody. Success is descriptive, not execution permission. See the
[owning entry guide](../workspaces/worth-query/docs/foundations/ordinary-application-front-door.md#owning-fixed-and-source-only-actions)
and the native SourceOnly authorization tests in `native_workflow_operations`.
Authentication or a cached command-owner match is
not sufficient for current disclosure authorization.

Completed source owners also expose `original_input()` as a read-only borrow of
the exact frozen encoded input, including recovered completion. It grants no
read, publication or reconstruction authority. Active and terminal custody
cannot claim a created locator through this metadata.

Generic hosts constrain bindings with `WorthQuerySourceOperationBinding<Schema>`
and call those ordinary owners directly. The sealed interface carries native
dispatch, not an authorization witness or a consumer-replaceable callback.

---

### Author, set up and export installed meaning

Follow the [joined application walkthrough](build-an-application.md#share-reads-then-use-installed-contracts):
author one exact shared decision-read scope, attach typed operation references,
install the actual program, select declared indexes through installed typed
lookup, and initialize Sources only inside fresh unpublished bootstrap custody.
Export the retained package through Host and use the existing SDK reconstruction
and fresh validation with an independently obtained installed identity.

The [ordinary workflow example](../workspaces/worth-query/crates/worth-query-certification/examples/ordinary_product_workflow.rs)
uses shared authoring and actual Directory Home installation. It hands off its
recorded original, reopens the same Home, readmits the input under fresh authority,
then checks the native result and retained read. The target scope belongs to the
encoded input. The combined Bank journey verifies graceful fresh-process
readmission and no-output divergent correction under the integrated owners.
Track C1–C3 crash-recovery cases and C5 retirement are complete on Directory
Home; full adversarial-oracle and Tier-3 certification runs in Track C4 / Landing 3.
The existing [managed-index setup consumer](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/managed_index/refusing/host.rs)
teaches typed provider setup and initialization without adding an index to an
application that has none. These descriptive contracts confer no extra read,
write, root or live-runtime initialization authority.

## Use requests and retained operations

Declare schema and program meaning through `worth-query-decl`, then install and
execute it through `worth-query-host`. Bind workflow vocabulary before retaining
operations or cloning the configured runtime.

Use the branch's selected program and an authenticated application request to
prepare an action. Retain its original input, key and operation across
`Progress`, `Pending` and `Refused` results. Supply a fresh authorized request for
the next advance, inspect its typed outcome, and close the returned owner when
its cleanup obligations are complete.

Drive workflows by matching their returned needs. For
`AwaitingProposal(RequiredWorkflowProposal)`, inspect the node, operation and
input type, then use fresh `prepare_workflow_proposal` admission. Use admitted
principal identity for actor checks and reacquire live workflow references from
the installed runtime after reopen.

Declare time- and signal-driven work with `conditional_operation`. Submit clock
or predicate observations through the installed conditional runtime and advance
the eligible operation through Query.

For business reversal, declare a domain operation with the required source,
authorization and effects. For branch adoption, retain the target branch's
native adoption result and handle its typed preparation and publication outcomes.

For fresh program installation inside an already admitted original execution request,
use `host::application_contribution::with_bootstrap_advancement_from_request` and pass
its phase first to `host::application_installation::in_memory_rostered_program_in_advancement`,
then the validated program, roster, declaration, configuration, build identity, World
limits and seed callback. To install a host-owned authorization clock in that same
bootstrap, use `in_memory_rostered_program_with_authorization_time_source_in_advancement`
and supply the clock after the callback. Setup spends the supplied request; the installed World keeps
its declared runtime request policy. Default installation entries still open setup
from that policy. See [installation funding](build-an-application.md#4-install-or-reopen).

For durable reopening under a separately funded opening request, construct
`WorthQueryApplicationHomeRequest::new` with
`WorthQueryApplicationHomeLocation::Directory(dir)` (using the same validated
program, roster, declaration, configuration, build identity, and World limits),
then call `.open_in_advancement(&phase)` inside the appropriate bootstrap helper
(`with_bootstrap_advancement` or `with_bootstrap_advancement_from_request`). The
Directory Home's durable journals and derived checkpoint are the sole model
source on reopen; `initial_state` is never replayed, and the installed World
keeps its declared runtime request policy.

For a successor program transition on an existing Directory Home, attach
`.with_program_transition(...)` on `WorthQueryApplicationHomeRequest` and call
`.open_in_advancement(&phase)` inside `with_bootstrap_advancement` or
`with_bootstrap_advancement_from_request`. Relational program transitions
(including resuming an interrupted or process-killed relational transition by
reopening with the same successor transition request) run on Directory Home;
authored Signal programme migration remains deferred to its later migration
phase and refuses before authoring. Bootstrap custody cannot admit
installed-runtime execution. For a prepared ordinary mutation,
`prepare_in_program_report_in_advancement` and `commit_report_in_advancement`
borrow the installed application's phase and accept allocation from that request
or a bounded descendant, without opening a foreign request. The interim D13
application-checkpoint restore/transition surface has been retired. See
[Directory Home reopening and transitions](build-an-application.md#4-install-or-reopen).

## Directory Home continuation limits

A Directory Home preserves all track-H durable families through graceful close
and fresh-process reopen. Program support, producer provenance, managed cleanup,
conditional and temporal definitions, workflow state, external dispatch/inbound
custody, adoption and original-operation owners use the installed Home journal.
Mandatory prerequisites are durable; ready outputs and read leases remain derived
or process-local. The retired phase-support table no longer gates admission.
Freshly authenticated requests and exact recorded owner DATA are still required.

A live resource is released by its live owner at graceful close, with the actual
release recorded against its obligation. Failed cleanup refuses close and retains
custody. Quiescent process loss with an outstanding live-resource release is a C3
case; empty fresh resources cannot stand in for a recorded release.

Branch adoption preserves the actual performed prefix and ordered remainder.
A cancelled Native effect without World occurrence/disposition refuses close with
`UnresolvedBusinessCustody`. After an unclean end, reopen retains it as recovered
`ProductUnpublished` custody that the same key continues without rerunning its
handler.
Durable World branch creation (Native and Signal forks), durable branch
retirement, and durable history disposal publish through World's authoritative
journals (C2.8). Track C1–C3 crash-recovery cases and C5 retirement are complete
on Directory Home; Track C4 / Landing 3 runs the exhaustive adversarial crash
oracle and Tier-3 certification. Do not substitute MemoryOnly for a Directory
application that requires persistence.

Durable relation pre-images, correction-bound compensation, authored/output
material and coupled-output corrections retain their named
`UnsupportedCorrectionRelationPreimage`, `UnsupportedCorrectionCompensation`,
`UnsupportedCorrectionOutputMaterial` and `UnsupportedCorrectionCoupledOutputs`
refusals. Scalar reversal and its original durable idempotency key remain available.

The source implementation admits divergent Directory correction targets through
existing exact ancestry and Home target custody. Reapplication no longer has a
blanket Directory entry refusal. A verified inverse declaration with both zero
fixed output roles and zero output role families proves there are no output
generations to inspect after reopen. An output-bearing inverse still requires
its authentic active-reversal output correspondence and material; unavailable
material remains a refusal, not evidence of an empty output contract. Fresh
source authority, canonical target membership and same-original idempotency
checks remain required.

The combined Bank graceful fresh-process journey verifies the no-output divergent
correction/reapplication path with real freeze operations and exact foreign-root
refusal. Output-bearing cold corrections still require their authentic material;
this result does not establish unsupported correction shapes or crash recovery.

Workflow discovery locators, required assessment occurrences, retained original
output demands and original workflow assessments expose owning recorded-DATA
codecs for a graceful process handoff. Discovery decoding compares the recorded
revision with the freshly installed validated application revision. These codecs
carry only locator, occurrence, durable position/basis, demand and restriction
DATA; decoding does not authorize, retain, adopt or advance. Fresh authenticated
workflow discovery, exact required-occurrence and demand equality, and actual
Home obligation readmission still decide continuation. The combined Bank journey
exercises this fresh-process handoff, including exact original-owner readmission
and subsequent dependency-driven advancement.

## Platform composition and court support

| Task | Owning API |
| --- | --- |
| Observe wall evidence or measure elapsed time in a platform runtime | Execution's `time::TimeSampler` issues samples from an injected clock. Foundational's `time::MonotonicInstant` checks boot identity before comparison or elapsed arithmetic. [Execution time](../crates/worth-execution/README.md#time-sampling) |
| Inject the elapsed clock for a Signal runtime | Set `SignalRuntimeBuilder::with_time_sampler` to share a sampler with Signal and its diagnostic consumers. The installed sampler supplies elapsed telemetry. |
| Drive an installed Bridge managed clock from live monotonic time | Install it with `BridgeConditionalExecutionView::install_sampled_managed_clock` and submit sequence numbers through `observe_sampled_managed_clock`. Due coordinates are nanoseconds since installation. A reboot refuses observation until the binding is replaced. |
| Receive Bridge operator reports | Inject a sink with `RuntimeBridgeBuilder::with_diagnostic_sink`. Delivery and replay failure recording publishes the policy-selected redacted, standard, or forensic report. [Boundary denial reports](coding-guidelines/diagnostic_reports.md) |
| Choose physical placement for admitted deterministic partitions | Use `workers::ExecutionPlacement` to build a worker policy for `ExecutionAuthority`; use the lease to inspect resolved placement. [Execution workers](../crates/worth-execution/README.md) |
| Reproduce a seeded court schedule with clock faults | Use `worth-dst::DstRunner` with a `Spec` and a `Seed`. [Deterministic simulation](../crates/worth-dst/README.md) |

### Native pinned reads and inspection

Acquire a `RelationalReadPort` through `runtime.read_truth().pin_read_capability`.
It carries the selected root and exposes borrowed relation aspect payloads and
fields, aspect versions, paired field support, and `read_content` against the
selected content directory. Use `bounded_relation_walk` to distinguish a
complete walk from node or depth exhaustion. The scope's work limit also
bounds adjacency scanning. Derived relation count and existence evaluate the
exact recipe without retaining a dependency roster. `orbit_of` and
`component_of` select installed aggregate groups through the aggregate reader.
Use `runtime.inspect_what_happened()` for residency pressure, connectivity
summaries and branch-scoped MVCC counter observations.

## Known gaps

- **Bank World cutover.** Bank's rail ingress uses Query's atomic inbound
  completion and monotonic wake APIs. Bank still uses
  `WorthQueryApplicationHome` for workflow attachment and request-scoped
  close, which `Home<P>` now exposes. Bank's HTTP correction descriptions
  still carry coordinates. The program derive does not declare the adoption
  authorization required by Bank's deployment-gated programs. Bank wires
  atomic verification to `NotifyDeath`. `RetransmitDeathNotice` does not
  install an inbound verification route.
- **Durable change-stream resume.** `home.streams().performed_publication_page`
  carries a live World catalog cursor with owner, allocation and revision
  affinity. Effect query cursors acknowledge positions in a live Bridge
  window. Host has no installed Query owner port that persists and readmits a
  checkpoint against the selected stream on reopen. The M15 Bridge protocol
  history does not supply that Query composition at this revision.
- **Workspace and preview diagnostics.** Exact product ancestry follows the
  retained World parent links. Personal workspace DAG inventory and history
  operations need the branch-native workspace owner. Bridge's last action,
  route and evaluation reports are operator Home observations. A Session
  diagnostic would need branch-scoped disclosure and an installed exact
  preview comparison port for the retained snapshots. Use the governed
  `compare_preview_to_main` lineage read for application-visible comparisons.
- **Correction history references.** Decl owns `HistoryRefValue` and the
  execution history owner generates its opaque references using World
  occurrence blinding. A correction receipt needs a conversion at that
  disclosure boundary. Copying a receipt coordinate into the opaque value
  would produce a different reference.
- **Managed watches and authority commands.** The `session.live()` governed
  and approved watch doors exist. The concrete approved-elevation and
  mixed-cause/exact-parent watch courts remain open. Delegation and elevation
  definitions currently enter through the Publication command APIs.
  `session.authority().with_command` supplies one funded request for
  phase-aware work. Dedicated Session command progression needs to carry the
  Session's policy through the command owner, including fresh admission.
- **Derived relations and resource hierarchies.** Authored query projections
  can read relations. Collection shaping consumes those disclosed rows.
  A separate derived-relation resolver needs an execution read contract.
  Resource close targets one retained occurrence. The installed Query
  Resource request exposes no parent/child selection or hierarchy
  cancellation port, though Bridge's resource owner supports hierarchy.
- **Memory frontier pins.** `home.storage().frontier_pins()` already delegates
  Directory pins to Store. Its Memory path needs the retention port installed
  when Query Execution constructs its owned World. Host borrows operational
  ports after installation. The owning Memory composition must install
  retention before consumers can switch from legacy physical-root pins.

Personal tree undo, redo, checkout and grouped gestures are held for branch-native
workspace history. The in-place [owned model](history-owned-models.md) and
[gesture](history-gesture-groups.md) work has stopped.

Record and aspect history records no actor, and workflow history records no
per-transition commit, so `causal_timeline` returns the two streams side by side
at one commit rather than one merged chronology. Referenced-by reads need one
installed reverse query per incoming relation because disclosure is declared per
query; `entity_impact` reports incoming relations that have none.

A Home has no commit-retention setting. The World retires a product commit no
snapshot, receipt or other retained read holds once newer commits supersede it,
and a record-history walk that reaches a retired parent refuses whole
(`is_retired_history_gap()`; `RetiredHistoryGap` in the World's
`CompositeAncestorSelectionDenial`). An audit view that must stay walkable
retains a session snapshot or the receipt of each commit it must cross; pinning
only an old commit does not keep the commits after it.

Field-level source provenance covers source disclosures whose query is rooted
at the scoped record; root-path, orbit, component, continuation and live
shapes refuse with `is_unsupported_field_shape()`. A source disclosure is
scoped like its operation, so an operation that creates a child under its
scope (a Site-scoped enrollment creating a Dossier) discloses the child only
through a root path. Its governed receipt is readable through
`reference_only()` inspection, and the child's changed aspects through
`record_history`. Its field values need inspection to evaluate the disclosure
query at the original commit under fresh governance (the receipt retains the
scope and parameters, not the selected children) and a diagnostic contract
over root-path reads; neither is built, and disclosing every child the commit
wrote would exceed what the query's parameters select.

Definition-extent workflow instance pages
(`WorthQueryWorkflowReadExtent::Definition`) do not list atomically born
instances. The native definition index orders instances by subject
coordinates, which a birth does not record. Subject pages list births. Adding
births to definition pages needs a new native index, and existing Directory
Homes must readmit it.

Forwarding a managed-index read/provider error from an invariant hook retains
its typed `ManagedIndex` failure category and diagnostic detail, rather than the
provider's live error object: that separate API owns type-erased, nonserializable
provider custody. Business failures needing value matching must use the rule's
declared `RefusalBinding` and `WorthQueryApplicationInvariantError::Cause(value)`.
Schema resolver/registration diagnostics and codec-contract breach detail also
remain diagnostic text. Framework invariant
program-activation/custody faults and caught panic payloads remain diagnostics
under the typed invariant identity, phase and failure kind: they diagnose internal
platform contracts and have no declared application value codec. These paths do
not discard a declared application cause or an original Native recovery stop.

The K1c Native content owner admits immutable typed frames and closes Native
transaction references before publication. Native external-member checkpoint and
journal recovery reconstruct their retained closure through the existing physical
member boundary (Relational embedded-checkpoint placement and the D13 interim
application-checkpoint path are retired). The field-bound Decl/Host content door,
managed Source acquisition and recorded correction closure use that same Native
owner. Directory Home reopen recovers current Native content. A restored
maintained Source without its live World image returns `RootUnavailable` until an
opted-in authored cold staging transition; bytes do not mint that image. Directory
Homes admit retained correction DATA from `query.corrections` against protected
World originals and Native bindings; fresh coordinate selection still requires
retained history. Missing history remains an explicit refusal. Bank’s `bank_application_home` attachment reuses the generic
Home with full static `BankSchema`, `BankApplication`, actual main/P1/P2 revisions,
full providers, principal binding, account index and invariant. It does not
attach workflow execution eagerly. Quiescent installed producers retire intact
for explicit reclaim only after exclusive executable ownership and authoritative
output-custody preflight; live aliases or undischarged work remain Busy. Activated
producer/async/workflow families retain their unsupported boundaries. Its
native scalar-output compensation subset uses current teller disclosure and
genuine Prepared/Replay custody for the retained inverse owner; it does not
admit authored content, coupled outputs or external compensation. Retain the
source history before closing Fresh and moving the head. After lawful inverse
close and graceful Home reopen, reacquire source and inverse history before
exact-key replay or another dependency edit. Descriptive receipts and decoded
coordinates never replace those current-owner selections. A decoded or cold Native envelope without its admitted historical
content directory returns HistoryNotResident. A dangling identity in an admitted
directory still returns MissingContent. K1c's bounded-cost courts measure complete frames at 1/2/4 MiB
and local reads/edits against 100/1,000/10,000 unrelated retained entries;
[qualification evidence](../plans/WORTH-query/milestone-9.19-k1c-content-slice5-evidence.md)
records exact invoices and typed bounds. Ordered numerical content uses ContentRef
at every size; values above the complete-frame ceiling refuse at admission.
Applications must not introduce a separate byte store. See the
[content boundary and slice order](../plans/WORTH-query/milestone-9.19-k1c-content-boundary.md).

A decision or computation `index_query` reads the committed admitted basis, or for a feature producer the applied candidate's before basis while the coupled assembly proves the Parent's Source unchanged. It reads the operation's own admitted scope, or a peer reached through a declared `operation_shared_owner_managed_index_read` relation. Reading a managed Parent from any other applied reader, or at a scope reachable only some other way, is refused rather than widened; each needs its own declared platform contract.

For implementation identity, use the whole-application
[`ApplicationBuildIdentity`](build-an-application.md#application-build-identity).
The build pipeline embeds one UUID; installation binds it to every producer.
A changed build UUID admits the same supported Directory program/schema
without eager regeneration. Directory demand verifies original accepted output before
same-build reuse and regenerates incompatible output only on demand, preserving
authored entity identities. Required-output records and source custody use the
common obligation journal; recovered receipt data grants no live authority.

WORTH has no platform network transport. The legacy `worth-server` crate and
its generated clients were retired with the internal Query engine. An
application that serves remote callers owns its transport adapter and calls
`worth-query-host` operations directly, as the Bank reference world's
`bank-http-adapter` does.

Use the capability table to find a supported task. Describe additional domain
meaning in the application:

- The meaning of a signature is its approval capability. Declare one
  capability per meaning.
- A reason for a change is domain data in the proposed input. The signature
  covers it through its input identity.
- Worklists and queues are derived views of domain state.

---

## Reporting a gap

If the five steps above leave you without a way, report it. Write:

1. **The task**, in domain-neutral terms (for example "a document must be
   signed by two different reviewers").
2. **What you searched**: the facade modules, rustdoc, examples, and this page.
3. **The nearest existing API**, with its facade path.
4. **Why it does not fit**, in one or two sentences.
5. **The known-gap row** it matches, if any.

Open an issue in this repository with that content, or give it to the platform
owners.

---

<a id="which-source-wins"></a>

## API reference and examples

- Read the facade's rustdoc for function signatures, type bounds and failures.
- Use [Build an Application](build-an-application.md) for the declaration,
  installation and execution sequence.
- Browse [runnable examples](../workspaces/worth-query/crates/worth-query-certification/examples)
  for complete installations and request handling.
- Use the [Glossary](glossary.md) for platform terms.

---

<a id="keeping-this-page-current"></a>

## Workflow and value reads

Use `read_workflow_instances` with an explicit Subject/Definition scope to read
retained workflow pages. Supply opaque-reference choices or native
carry-compatible intent to adoption, and handle its typed workflow denials.
Request instance-enumeration authorization separately from definition metadata.

### Typed record updates

The declaration facet exposes `fragment::Column<Key>` and `ColumnKey` for
zero-sized, nominal selectors usable in projections and edits. Record builders
declare column posture with `.posture(ColumnPosture::Key)` or
`.posture(ColumnPosture::ReadOnly)`, and can override a legacy scalar default
with `ColumnPosture::Writable`. Use `.then(other_fields)` to compose wider
records. Nested `Option<Record>` carries a structural presence column and
refuses malformed partial rows.

On a fragment candidate view, `apply_edit` accepts an `EntityEdit` built from
`FieldEdit::Keep`, `Set(value)`, and `Clear` for optional scalar columns.
Whole-row writes on existing entities require every column to be writable.
Use whole-row writes for nested optional entity records and exclusive case
transitions. Scalar relation initialization also refuses nested record members.
Hand-written scalar writes require `OperationWrites<Op>` on the selector's
nominal key or on the type alias for path-based selectors. Installed operation
admission checks the exact column in either case.

### Explicit optional aspects

Applications declare whole-aspect absence with
`ApplicationSchemaDeclarationBuilder::optional_aspect` through `worth-query-decl`.
`aspect` remains Required independently of each field's presence. Installation,
value meaning, predecessor comparison and current package archive record protocol8
retain this law. Native producer births with absent payload require every actual
binding to be a supported Optional EntityField struct; Required and Defaulted
aspects do not acquire absence permission. Tracked reads retain Optional whole-aspect absence independently of field absence; another field materializing that aspect invalidates the read. See the compiled `optional_aspects.rs`
example in [build guidance](build-an-application.md#whole-aspect-absence).

Native Relational entity updates use `facade::transactions::FieldAuthoringPatch`
for field sets, exact field clears, and whole-aspect clears. Use
`UpsertOptionalOrNoopClear` to initialize an absent Optional struct when its
required fields are supplied or to observe a no-op when clearing an absent
Optional aspect. Disjoint patches against the same entity in one worker batch combine
at their first authored position. Overlapping edits and writes combined with
deletion refuse the batch. Query's installed operations use this path while
retaining their field observations and write grants.

For explicit scalar storage, pair `aspect` or `optional_aspect` with
`scalar_aspect_field(entity, field)`. The aspect must contain exactly that Required
primitive scalar field; installation refuses extra or optional children and
structured canonical carriers. `field` continues to declare Struct storage.
Ordinary field readers/writers and installed query projections use the exact
scalar binding. Optional-parent reads use `ApplicationQueryOptionalAspectFieldRef`.
For a source-connected `u64` input, use `U64ApplicationValueBinding`, an ordinary
producer input query and a Struct output on the same full-generation subject.
Admit the source-disclosure and output-query bindings independently; scalar
storage alone supplies no producer connection.
For a Scalar producer output, use the same explicit storage declaration and
ordinary field writer/output role. Build its readiness with `for_field` and
`field_dependency` on the actual output field, then project that Scalar field
from the settled observation. Readiness seals the physical binding and consumes
the Scalar `WholeAspectSet` event; a changed Struct sibling cannot supply the
queried output's missing revision or effect.
`producer_commit()` names current settlement; `output_publication_commit()` names
the actual field-producing publication. A selected own-publication continuation
can carry one publication candidate across the same admitted source occurrence.
A canonical mutation of its output records resets the candidate; a successor's
own eligible publication can replace it. Mixed field origins are not a history
lookup. Connection still requires the candidate's original
source/input occurrence, current full-generation output role and exact observed
revision/contract/canonical effect. Currentness and admissions remain fresh.
For an output-join refusal, `producer_connection_refusal()` preserves the coarse
`OutputUnconnected`; `producer_output_refusal()` describes the furthest disclosed
output-join candidate's failed revision, binding, contract or canonical-effect
condition. It exposes no values or identifiers and returns `None` before
diagnostic admission or for source/input and request refusals.
See [scalar storage and source connections](../workspaces/worth-query/docs/capabilities/cross-runtime-causal-inspection.md#explicit-scalar-aspect-storage).

Ordinary Query reads use installed result cardinality and fresh per-read admission;
`request.query(intent).limit_results(n).execute()` narrows that cardinality.
`request.query_batch(intents).execute(&phase)` runs installed read slots under
fresh per-read authorization. Supply intents in the batch's declared order.
Live declarations name cause/binding/effect/scope/target meaning without a resource
contract. Request Live controls retain channel buffer capacity and materialized-record
cardinality; their managed queue occupancy is released on delivery or normal close.
For ordinary derived readiness, use the
[typed field builder](build-an-application.md#canonical-nested-values-and-derived-readiness)
against the completed declaration. The lower-level
`WorthQueryOutputReadinessContractBuilder::new` accepts a native projection for
families that own that projection directly. Use `.with_output_equivalence(...)`
to select the settled-output comparison and bind the matching provider when
the contract names a registered comparator. Supply an effect-free synchronous
predicate over the declared field dependencies.


### Writeback refusals

Read `BridgeWritebackError::authority_denial()` to inspect the original
Query refusal and project its report under the receiving audience's policy.
For a rejected async commit report, obtain the Bridge error from
`rejected()?.authority_denial()`. The Bridge error retains the original
`Error::source()` chain.

### Native transaction dry-run

Call `BranchBoundRelationalTransaction::dry_run(&lease, &runtime)` to run
the Native validation and preparation pipeline, including commit-boundary
invariants. The successful receipt describes a discarded candidate. This
primitive is available through the Relational facade. Use
`session.dry_run(intent)` for a sourceless application action. It runs the
same governed decision and Native candidate preparation and returns the
discard receipt. The process-local attempt ends before World opens a
publication. Intents with coupled or authored publication stages currently
return a proposal-binding denial.

### Managed Signal observations

Use the selected product's `conditional_clock(execution, handle)` and
`port.subscribe_signal(execution, options)` to read settled Signal transactions
from its installed clock. `BridgeManagedSignalSubscriptionOptions` carries
the Signal `ObservationPolicy` and Bridge delivery options. Fund each
`read_one` and `acknowledge` with a caller request. A delivered decision and
the clock's execution provenance expose `previous_temporal_value()` for the
exact retained value before the wake's evaluation.

For derived output readiness, select `with_output_equivalence` on the
contract builder. Bind a registered family to the matching installed node
with `bind_host_output_comparator_provider` or its authored counterpart.
Signal uses that provider to decide whether to invalidate downstream work.

### Managed asynchronous resources

`decl::application_resource` declares process-local resource input/result/failure
codecs, provider role, finite capacities, twelve asynchronous policy families, four independent
action requirements and explicit disclosure slots. `schema.installed_resource`
resolves this meaning against actual typed recipes and the installed principal
and scope binding. A transported codec description grants no provider, action or
completion authority. For Host entry, provider progression and cleanup, see
[application resources](../workspaces/worth-query/docs/capabilities/application-resources.md).

`ApplicationResourceDefinition::with_policies` selects the complete
`AsyncResourcePolicies` bundle. Use the family-specific builders for local
changes to retry, cancellation, revalidation, or other policies.
`ResourceLifecyclePolicy::Unrequested` is the initial state admitted by Signal.
Signal issues subsequent lifecycle states as requests progress.
Query's managed pools install independent keyed Signal nodes. This resource
path has no declaration for parent and child occurrences or for cascading
provider cleanup across them.
`WorthQueryClosedResource::cancellation` exposes the Signal cancellation grace
period with admitted CleanupDetail.
With stale-after revalidation enabled, call `resources.advance(&mut handle)`
after completion to consume the due Signal wake and refresh the same resource.
`ResourceRevalidationPolicy::ExplicitOrDependencyChange` reports
`RevalidationPending` on the next resource observation after a matching
Relational touch. The output continuity policy controls visibility of a prior
result. Revalidate a live request with `revalidate()`. Once a completed
request is released, close its handle and start a fresh one. The same native
dependency check fences late completions and writeback.


Installed resource access purposes carry only their actual action and requested
disclosure facets. Close has no Inspect or result obligation; detailed close adds
only cleanup detail. ResourceRead admission binds that exact installed contract
to genuine provider capacity, without borrowing the Access query's payload plan.

Retain the handle or receipt's `obligation_identity()` to address its original
work after reopen; that descriptive identity grants no authority.
Directory Homes retain declared process-local resource work in the shared Query
obligation history. Graceful close freezes accepted ingress, runs the original
provider/queue/Native release and records its actual terminal; pending cleanup
refuses close. After reopening with fresh provider/clock owners, use
`application_resources(...).retained_state::<Binding>(&input, identity)` to inspect original
identities and typed terminal posture, `with_retained_result` for an authorized
committed result, and `discharge_retained` for the logical obligation. These use
the installed State, Result and Close purposes independently. Use the `_governed`
State/Result forms with a fresh capability when the declaration requires metadata
governance. Unverified ingress
never becomes a result, and cold discharge never restarts the external provider.

The internal engine's owned async entry returns a move-owned custodian. Entry
refusals return any admitted custodian in `WorthQueryOwnedAsyncRuntimeStop`;
timeout/retry/revalidation borrow that same owner mutably. Immutable retained
witnesses select their original occurrence and do not become successor custody.
The UI opening adapter preserves and cleans up the actual refused-entry owner.
This internal integration remains separate from the application's installed
provider and fresh action/disclosure path.

The lower Bridge resource declaration can explicitly opt a queued producer into
process-local retention. Its move-owned release consumes only that producer's
genuine terminal/queue/completion custody, preserving both owners on refusal and
returning distinct released evidence on success. Host uses it to release actual row custody before returning its
Native slot under fresh action and disclosure admission.

For asynchronous resources, the lower World/Bridge owner binds each admitted
request to the exact committed Relational target, including populated forks
whose branch version is zero. Empty targets return typed `NoCommittedSource`
on that committed-source entrance before Signal admission. The explicit internal
`admit_owned_bridge_async_request_at_branch_head` route instead retains a genuine
observed head snapshot without a commit or fresh-currentness claim; the read-only
UI presentation backend uses that posture. The separate managed resource
entry through Decl/Host uses the declared provider and fresh action/disclosure
path in [application resources](../workspaces/worth-query/docs/capabilities/application-resources.md).
See [native async source custody](../crates/worth-runtime-world/README.md#owned-async-source-binding).

### Typed relation initialization

Declare relation-owned rows through `WithAspects<Relation, Aspects>` in the
source entity's `Relations` tuple. Bind each row with `Record<Row>` and derive
its typed handles with `RelationFieldSelection`. An operation needs both Link and explicit
field initialization targets; its typed writer retains fields only on a newly
created relation with a same-program handle. Native touch admission enforces the
same contract for raw candidates. Bootstrap invariant readers can inspect those
actual physical payloads through `relation_field`; ordinary operation and query
readers do not acquire that privileged door. See
[relation payload creation](../workspaces/worth-query/docs/modeling/relation-laws.md#relation-owned-payload-at-creation).

Native derived-index definitions retain their original owner-issued IDs through
both checkpoint and canonical journal recovery. Register with `index_authority()`;
the next actual authoritative commit carries the pending definition prefix.
Checkpoint CHK18 captures the same full catalog/frontier cut, and artifact v4
requires the delta in every envelope projection. Recovery accepts exact overlap
without reallocating IDs; derived generations still use existing build/demand
owners. Preparation and uncertain/refused publication never acknowledge catalog
coverage. See [durable index definitions](../crates/worth-relational/README.md#durable-index-definitions).

Native callers can retain opaque caller meaning with
`facade::mvcc::RelationalCallerAssociation::from_bytes` (nonempty, at most 4096
bytes), then consume a validated proposal through `bind_caller_association`
before its one existing canonical preparation. Candidates and canonical
envelopes expose immutable association observations; prepared candidates cannot
be rebound. Artifact v4 and checkpoint CHK18 preserve the bytes through Native
recovery and refuse older versions. Native interprets no World meaning, and the
bytes confer no completion or durable-effect authority. See
[opaque caller association](../crates/worth-relational/README.md#opaque-caller-association).

The same canonical envelope and live result share one original immutable
`facade::transactions::RelationalCommitSemanticResult`: exact create text and
assigned identities, changed records, structural and summary meaning, actual
publication counts, and original validation execution/check/decision meaning.
The image excludes live snapshots, timings, work measurements and publication
claims. Required per-commit `facade::durability::RelationalAssociationDiscovery`
allows associated subjects to be selected without reading unrelated cold bodies.
Missing images/discovery and older artifact v1/v2/v3 or checkpoint CHK13/CHK14/CHK15/CHK16
refuse; decoded descriptions do not grant recovered publication authority.

To record an exact current Native component, call the concrete basis service's
`export_recorded_current_component(execution, &basis)`. Its Native-owned serde
reference distinguishes `Empty` from a canonical commit's actual receipt,
position, artifact digest and roots, and retains canonical-frame reference axes.
Stale and foreign admitted bases refuse. The description confers neither durable
source qualification nor recovery authority; see
[record a current Native component](../crates/worth-relational/README.md#record-a-current-native-component).

The same basis service's `export_recorded_retained_component` exports the exact
original admitted and pinned subject after head advancement, preserving its
original receipt/position/digest. Historical Journal and checkpoint subjects use
request-driven catalog materialization; independent body readmission checks the
complete authoritative payload, while resident canonical identity avoids that
reconstructive comparison. Failed source demands refuse explicitly. Native
recovery binds root images to the original source envelope before subsequent
commits make them historical, preserving original validation without executor
replay. Recorded-component admission checks the complete authoritative payload.
The durability authority provides
`discover_associated_effects`, `discover_all_associated_effects` and
`readmit_associated_effect` for selected or all opaque associations: discovery leaves unrelated bodies cold, and readmission verifies
the exact retained Journal source/index/body rather than a resident re-encoding.
Associated Memory refuses. Matching performed route flags distinguish pending
from settled; `CheckpointReadmitted` describes directory evidence only, and
missing registration never implies settled. These descriptions confer no
recovered publication capability; see
[readmit an associated Native effect](../crates/worth-relational/README.md#readmit-an-associated-native-effect).

For actual reconstruction, `durability_recovery().recover_with_authority` returns
the existing Native recovery authority. Its `admit_recorded_component` admits
exact source-produced Empty or canonical images with actual observation pins;
canonical Memory and missing/foreign/mismatched images refuse.
Its closed-readmission `discover_recovered_associated_effects(execution, &runtime)`
checks exact recovery/runtime affinity before the same complete associated
inventory, even when empty. It grants no live publication fence or absence proof.
Its descriptive
`recorded_publication_successor` selects the original after-reference from the
same source-backed effect and this recovery's captured observations when a crash
preceded the caller's occurrence; missing/ambiguous images refuse, and it grants
no adoption. Its `admit_recorded_publication` consumes the actual readmitted associated effect and
original before/after references, verifies matching settled/recovered owner state,
and acquires both real component leases before issuing the concrete
`worth_proof::RelationalPublicationReadmitted<RelationalRecoveredPublicationCustody>`.
Readonly observations use weak owner/source identities; the concrete phase owns
real pins and transfers them once. Refusal retains source data and partial custody.

For one provider-issued placement registration, consume
`RelationalDurableMemberCustody::into_retirement()` and retain the actual
`RelationalDurableMemberRetirement` across Busy, Stopped and typed refusal.
Advance borrows the original issuing source, whose weak allocation identity was
captured at acquisition; unrelated callbacks cannot release the payload.
Complete releases only this local share. Unknown opaque/composite providers
refuse. Retired payload reclamation and generic Drop remain unbudgeted; this
does not qualify whole cold close. See [provider custody retirement](../crates/worth-relational/README.md#retire-one-provider-member-custody-share).
Native never fabricates a live result. CHK18 preserves required exact canonical
component headers and explicit Empty/schema headers from current cells and live
external component leases. One brief Native retention-owner cut linearizes external acquire/release/Drop
with capture. Capture owns the selected actual bases through complete actual
selection acknowledgement or last-capture abandonment after original lease
release; reopened historical artifact bodies stay cold until exact source/root
admission acquires real pins. Plain observations and released leases add no durable
component obligation. Missing selected material refuses. Store/World recovered
adoption and the coherent Home checkpoint cut remain integration obligations; see
[admit an original recovered publication](../crates/worth-relational/README.md#admit-an-original-recovered-publication).

The same weak basis service's `release_commit_result_snapshot(&CommitResult)`
releases only that immutable Native-issued result's original published snapshot.
It validates same-owner registration identity and result/snapshot axes. Released
means actual removal; AlreadyReleased requires that original registration's
actual released fact, not absence. Foreign, mismatched or unknown bindings refuse;
independent reads survive and result Drop does not auto-release. See
[original result snapshot cleanup](../crates/worth-relational/README.md#release-an-original-commit-result-snapshot).

For request-bounded original-result retirement, that same service exposes
`begin_commit_result_snapshot_cleanup(Arc<CommitResult>)`. Its owning task's
`advance(request, &actual_native_owner)` checks real owner/cell affinity and
returns owning pending/refused progress or the original result on completion.
The original cell retains actual removed custody until observation/lane/registry
retirement finishes; removal alone never means cleanup complete. Home/World must
retain the task and original result across stops and lost responses. Independent
readers survive. Generic final Drop and whole Native/Home teardown remain outside
this request-bounded advancement contract.

An owning platform lifecycle can consume its actual immutable Memory Native
handle with `into_memory_close`, retaining the opaque phase outside callbacks
and advancing it with the original request. Actual source/shared affinity,
accepted work and explicit registrations refuse; sealed steps retire genuine
cache observations and head tokens while independent readers retain custody.
Completed private allocations expose only explicit unbudgeted reclamation;
incomplete Drop is unbudgeted abandonment, never a successful close. This is no
durable Home or arbitrary-destructor deadline guarantee. See
[Memory Native retirement](../crates/worth-relational/README.md#retire-an-immutable-memory-runtime).

### Native record and aspect history pages

The Relational owner provides a retained cursor inside one exact selected commit:
`retain_record_history_subject` resolves an exact entity/relation generation in
its admitted root, including retained tombstones; `record_aspect_history_cursor`
requires independently owner-issued exact commit selection. Each `next_page`
bounds canonical record visits, returned entries and newly allocated page backing
under the original request. A finite `retain_record_history_selection` can be
reused by exact per-commit cursors; each cursor keeps independent source custody.
Serial and inherited accounting stays with the retained owner until its final
drop. It retains the canonical envelope without copying
its patches. This native cursor does not establish World product ancestry or
application disclosure. World's `open_exact_product_history` and staged one-parent
pages supply genuine retained product ancestry, fork inheritance and exact
component evidence, with typed refusal at retired gaps. The existing
`select_product_branch_ancestor` also requires an unbroken raw-parent path.
For endpoint ancestry without missing intermediate contents, use World's explicit
`select_retained_product_branch_ancestor`: the same owner follows only its recorded
retirement splices, retains the actual source, rejects siblings/foreign owners and
honors the original request and finite selection bound. Query's recorded-source
correction uses this endpoint proof alongside independent Native evidence and
disclosure checks. Exact selectors and pages keep refusing retired gaps.
They retain the pinned source instead of reading a newer live head; see
[exact product history](../crates/worth-runtime-world/README.md#exact-retained-product-history).
The installed Decl/Host route declares an
`ApplicationHistoryQueryDefinition` over a real `SubjectRead`, captures only its
disclosed exact generations, and opens/continues a bounded cursor at a pinned
product with fresh SubjectRead and independent metadata admission.
See [installed capture and paging](../workspaces/worth-query/docs/capabilities/record-and-aspect-history.md)
for the API, separate capability decisions, typed gaps and final release.
See [native paging and retention](../crates/worth-relational/API_OVERVIEW.md#bounded-record-and-aspect-history).

### Create independent component forks from retained truth

Platform owners can admit an original Native basis
through `fork_port().admit_retained_fork_source(&basis)` and consume its typed
source with `fork_retained_branch`; under a durable medium this is the durable
`RetainedFork` transition described in
[Durable Relational branch lifecycle](#durable-relational-branch-lifecycle).
World's branch port admits an original
`ProductBranchObservation` through `admit_retained_branch_source_with_request`.
Memory uses `create_product_branch_from_retained_source`. Directory passes
`RuntimeWorldHomeBranchCreationRequest::from_retained_source` with the selected
program proof to `create_home_product_branch`. Both profiles require exact
fork destinations for each component and Signal's original exact source.
Retain any partial effect owner through
cleanup. See [Native retained forks](../crates/worth-relational/README.md#fork-an-actually-retained-root)
and [World retained creation](../crates/worth-runtime-world/README.md#create-a-branch-from-retained-component-truth).

### Archive a World product branch

Use `world.branch_port().archive_branch(&request, occurrence)` to stop
publication on an inactive branch and preserve its selected commit, ancestry
and component pins. The primary branch, selected root and any occurrence held
by a `check_out_branch` lease refuse archival. Directory Homes restore archival
status before serving. Read `is_archived()` in the installed branch inventory.
A caller recovering an unfinished original uses `reclaim_expected(&request,
handle)` with a fresh handle from the recovered catalog to inspect its expected
source.

### Durable Relational branch lifecycle

Platform owners holding a `RelationalRuntime` (`worth_relational::facade`) drive
branch lifecycle directly; each transition is durable before it is live, and a
refusal or unresolved fate leaves the branch as it was.

| Task | Entry point | Result and refusals |
|---|---|---|
| Fork from the active head | `rt.observe_fork_source(&branch)` then `rt.fork_branch(&execution, target, source)` | `RelationalForkOutcome`. The immutable source root is shared by identity; no base state is copied |
| Fork from a historical (retained) root | `rt.fork_port().admit_retained_fork_source(&basis)` then `fork_retained_branch(&execution, target, source)` | `(RelationalForkOutcome, AdmittedRelationalBranchBasis)`. A durable medium records a `RetainedFork` transition naming the exact historical root; recovery rebuilds that root and replays the fork without copying base chunks |
| Archive | `rt.archive_branch(&execution, &identity)` | `ArchivedRelationalBranch`. The branch keeps its selected root for historical reads and refuses new commits (`RelationalPublicationDenial::Archived`) |
| Delete | `rt.delete_branch(&execution, &identity)` | `RelationalBranchDeletionOutcome::Deleted(DeletedRelationalBranch)`, or `WaitingForActiveOperations(RelationalBranchDeletionPending)` while operations still hold it. Only that branch's root reference is dropped; siblings and live readers keep theirs |
| Reuse a deleted name | `rt.fork_branch(..)` naming the deleted branch | Refused with `RelationalForkDenial::RetiredTarget`, also after a crash and reopen; a crash at any barrier never resurrects the branch |
| Prepare on several branches at once | `rt.prepare_branch_transaction(&execution, tx)` per branch, then `rt.publication_port().compare_and_publish(&execution, prepared)` | Preparation takes no whole-Store lock. At publication each candidate is revalidated and composed onto the Home frontier current at that moment, so a concurrent branch's published root is kept; a branch archived meanwhile refuses with `RelationalPublicationDenial::Archived` |

Divergent branches over shared chunks keep distinct identities, ancestry and
selected roots across restart. Store certifies these paths in the `store_m4_dst`
scenarios S4 (lifecycle with crash cuts and reopen) and S9 (concurrent
preparation and the archive race) in `worth-store-court-application`.

### Reclaim space through ordinary Home checkpoints

There is no reclaim call to make: every completed Home checkpoint runs bounded
reclaim passes that retire superseded segment generations (each inline append
leaves one) and rewrite-displaced artifacts no live reader, pin or lease still
reaches. Certified by `consumer_acceptance` (Daymark, Bank World, Semantic Git,
`space_return`) in `worth-store-court-application`, including a crash and
reopen. Known gap: records only a retired branch or pruned basis reached are
not released yet, so their bytes stay on disk
([Release history and reclaim space](application-home.md#release-history-and-reclaim-space)).

### Resume a retained-basis historical cursor

Applications use the Host calls in the
[task index](#task-index) row "Read a retained revision page by page"; the full
contract and the `HistoricalReadDenial` disposition table are in
[Read retained history with a resumable cursor](application-home.md#read-retained-history-with-a-resumable-cursor).
A `RetainedBasisToken` records a canonical key position, never a physical index
offset, so a resume after `discard_auxiliary_indexes()` on the Home's
`DurableHistoricalBasisStore` (or `MemoryHistoricalBasisStore`), or after the
basis's history is consolidated, returns the same rows with none skipped or
repeated. `HistoricalCursor::peek_borrowed_row` lends the last row as a
`BorrowedHistoricalRow` tied to the cursor's reader loan; it cannot outlive the
cursor.

### Stream a large value in bounded windows

`ValueReader` is public on `worth_relational::facade::storage` together with
`open_value_reader`, `ValueLocator`, `ValueReadError`, `ChunkMemberSource`,
`RelationalDurableMemberLocator` and `WorkingSetAccountant`; the Query Host does
not wrap it. `open_value_reader(&accountant, &source, locator)`
takes a `ValueLocator { member, offset, length, value_sha256 }` and allocates one
window of at most `streaming_window_bytes`, charged to `max_in_flight_fill_bytes`
before allocation. `next_window()` lends each window as a slice borrowed from the
reader and returns `None` after the last; the read that reaches the end verifies
the whole value's digest before returning the final window. Refusals are
`ValueReadError::{MemoryExhausted { requested, available }, OutOfBounds, IntegrityMismatch, Member(cause)}`.
There is no whole-value read, and a window cannot outlive its reader; the
compile-fail fences in `docs/dx-reference/store_m4_spike/tests/real_ui/` keep it
that way.

### Growth laws under a fixed `ResidencyBudget`

The `store_m4_dst` S10 scenario scales four axes independently by 10x under the
same `ResidencyBudget`: database size on disk, record cardinality, pending
reservations persisted across reopen, and retained commit history. On every
axis it asserts:

| Operation | Law | Measured as |
|---|---|---|
| Whole-Home pin plus Relational fork | O(1) | Zero cold members faulted at 1x and 10x; bytes written at 10x stay within a fixed bound of the 1x fork |
| Local single-record edit | O(touched) | Cold members faulted at 10x stay within a fixed number of the 1x edit |
| Checkpoint cutover | O(touched) | The carried pin roster equals a full-scan oracle, while the routes inspected stay within a constant factor of 1x and, on large roots, below the total route count |
| Reopen | Bounded | The same number of cold members faulted at 1x and 10x, and a bounded number of cold commit reads |

The laws are relative headroom checks between 1x and 10x, not fixture page
totals. They bound cold reads, not residency: editing one record still makes
its whole region resident, so a large placement group (for example a B-rep
vertex with hundreds of incident faces) needs a head budget and an in-flight
fill allowance that cover that region. The
[consumer acceptance courts](../workspaces/worth-store/crates/worth-store-court-application/tests/worth_store_court_application/process/application/consumer_acceptance/mod.rs)
exercise these laws for Daymark, Bank World, WORTH CAD and Semantic Git
consumers.
### Select retained entity payload while preserving current surrounding truth

Platform owners with a memory-only Native runtime can transfer a pristine
current branch transaction, an actual retained basis and a full entity ID to
`preparation_port().admit_retained_entity_selection`, then consume the selection
with `prepare_retained_entity_selection`. Publish or discard the returned
candidate through the existing owner. Other records and intervening history
remain current; installed invariants still judge the proposed payload.
Handle identity/schema/currentness refusals and retain application permission
and model-scope admission separately. See
[Native retained entity selection](../crates/worth-relational/README.md#select-a-retained-entity-payload-on-current-truth)
for lifecycle and persistence limits.

### Graph-read admission in the default Query workspace

`worth-query-admission::integration::review_graph_read_access(requirements, inventory)`
checks read requirements against the available native index inventory. Handle
typed async, persistent-index, capability-registration or unsupported refusals.
The execution receipt retains the admitted plan and executor observations.
Use inline execution for supported synchronous reads; an asynchronous requirement
returns its typed refusal when native asynchronous support is unavailable.

### Retain privileged read authority when reopening a Directory Home

The composition root reopens its `WorthQueryApplicationHome` and calls
`home.retain_invariant_projection_authority()` to receive a
`WorthQueryApplicationInvariantProjectionAuthority` bound to that readmitted
installation. Each retained authority owns a distinct selector namespace and
grants read-only invariant projection without replaying `initial_state`.
Ordinary runtime holders cannot mint it from a bare `runtime()`.

### Observe admitted operation snapshots and component cohorts

`WorthQueryApplicationProjectionAuthority::read_admitted_operation` lends
an `InspectProjectionReader`. It supports typed reads and fragment records
while target issuance belongs to an admitted mutation projection.

`graph_component_of` on an operation reader requires both a derived relation
read grant and an installed component read grant. The returned identity and
membership come from the same Native cohort. Projected component census queries
return carrier rows in each cohort's native member order and retain complete
cohort identity and visibility evidence.

A reading can implement `WorthQuerySimpleReading` for a result produced during
the loan or `WorthQueryReading` to compute on owned observations after the loan.
The installed reading inventory has its own digest, independent of program
revisions. Producer providers can refer to their bound source, query and value
types through `WorthQueryProducerSpec`.

An invariant can use `view.fragment(marker)` to read typed records and exclusive
groups, `view.relation_field` to read a typed relation payload, and
`view.cases_of` to observe a declared finite case roster. These reads use the
invariant's original work budget. Failed storage or codec reads refuse the
commit with invariant access evidence, even if the authored rule returns its
own domain refusal.

Invariant name resolution uses the original read budget, including for cold
name rows. Use `resolve`, `resolve_relation`, and `resolve_group` to follow a
held name in either view. The proposed view combines the retained name index
with the commit's validated record postures and verified group transitions.

### Inspect native checkpoints and rejected-proposal reservations

Query's interim application-checkpoint inspection surface has been retired with
D13; ordinary application reads use query and invariant-projection APIs on the
reopened Directory Home. Native-owner diagnostic consumers use
`RelationalNativeCheckpoint::inspect`.
`NativeCheckpointModelBytes` keeps exact byte equality for no-effect and
atomicity comparisons within one runtime. Across known source and recovered
owners, `RelationalCheckpointInspection::model_matches_rebound_runtime` takes
their actual `RelationalBranchIdentity` values. It validates original branch
observations and fork provenance, compares every non-cell byte slot exactly,
and compares the complete typed branch-cell roster in its canonical runtime
frame. Malformed cells return existing typed checkpoint-mismatch denials.
This reconstructive comparison grants no basis, custody or service authority.

`observe_record_reservations` on that runtime starts an owned, bounded observer
for actual Native reservations in this runtime on the current thread. Drop ends
it, including on unwind. Its explicit diagnostic allocation policy funds fixed
backing; `report(policy)` seals a funded immutable prefix. Reports retain entity
and relation coordinates even when the proposal refuses. Capacity, request and
physical allocation failures return typed incomplete-evidence failures; no
partial report is certified as complete. Other runtimes/threads are excluded.
Observer recording costs O(active observers) per reservation; starting reserves
O(maximum records), and sealing a report copies O(observed records). The observer
never changes allocation or publication semantics. Scope it around the proposal
being diagnosed; concurrent proposals on other threads are independent.

`CheckpointAllocatorInspection::verify_reported_advance(after, reservations)`
owns the allocator comparison for both Native and Query consumers. Pass the
before/after decoded frontier and generation slices and the complete observer
report, converting records with `CheckpointRecordIdentity::from`. It accepts
only contiguous appends and one generation step per reservation; duplicate,
missing, backward or unreported coordinates return a typed
`CheckpointReservationAdvanceDenial`. It is reconstructive diagnostic work,
O((A+R) log(A+R)) time and O(A+R) scratch. Applications separately compare their
model bytes; they must not reimplement allocator arithmetic.

Checkpoint restore deliberately refuses unknown fields in the Native checkpoint,
allocator, partition, arena, frontier and generation rows as `CorruptCheckpoint`
before publishing any state. Inspection uses that same closed grammar. Current
and supported legacy writers emit only their declared fields, so their bytes
remain accepted; no checkpoint version was reinterpreted or migrated. A payload
with extra fields that an older reader happened to ignore is outside this
compatibility window and now refuses. Future field additions require an explicit
protocol/version admission decision rather than silent forward compatibility.

### Whole-aspect restored support

Recorded correction supports genuine `SourceAspectRevision` witnesses. Native
resolves the complete installed scalar or struct field roster at both exact
full-generation roots and compares complete aspect presence/content under
compatible entity kind, binding and contract. Query selects Lifecycle, WholeAspect
and every actual Field coordinate, including authored no-ops. Strict original
revision verification and canonical performed cancellation remain required;
matching values alone do not authorize restoration. Unsupported shapes and
unavailable canonical evidence retain typed refusals under the original request.


### Native public-only Source maintenance

The Native compiler substrate can register an exact schema-bound program with
`RelationalRuntimeBuilder::managed_index_source` or the initial installer's
`install_with_managed_sources`, without inventing an invariant. The receiving
registry validates actual membership/projection owners and derives structural
access; original request controls and the existing Source participant own all
maintenance. Live installation receipts bind the complete Source roster through
checkpoint readmission; Source-affected codec transitions remain unsupported.
Query bindings can request `ApplicationManagedIndexMaintenance::Native { cold }`
through their defaulted `MAINTENANCE` constant and existing provider installation
entrance. One combined roster supplies public and invariant audiences; Refuse
wins. Explicit portable v5 supports optional refinement; default v3/v4 meanings
remain unchanged. One-shot Parents can use `ApplicationQueryBasisSupport::current_only()`;
explicit retained reads refuse before provider execution. See the
[public maintenance plan](../plans/WORTH-query/milestone-9.19-phase5-query-maintenance-plan.md)
and [authoring guide](build-an-application.md#construct-committed-provider-indexes).
Bank's current-account Parent is qualified on its existing v1 Native Source.
Actual topology face discovery remains unfinished. The topology entry's existing
positive-turn invariant now uses the shared exact integer orientation predicate
over its full u64 metre/model-local domain; opposite and zero turns retain typed
invariant refusal. This numerical prerequisite does not supply spatial discovery.
See the [orientation evidence](../plans/WORTH-query/milestone-9.19-phase5-topology-integer-orientation-evidence.md).

The existing Query-free box/tree/segment-contact owner supports the sealed signed
fixture and full-u64 Metre/model-local coordinate classes through one typed
`IntegerBox2<Space>` implementation. Cross-domain operations are type errors;
a unit/frame class alone does not establish model-instance affinity. The concrete
`TopologyLengthBinding` also retains its original UInt64/nonzero wire meaning and
supplies bounded admitted decoding with the original refusal. These generic fixes
remain qualified independently of the removed public Scene/Face application.

Phase5 qualifies Bank and the existing bounded box/prefix provider contracts.
Real CAD geometry/topology/contact integration and actual-face scale acceptance
belong to Phase6 in the private application. See the
[public cleanup evidence](../plans/WORTH-query/milestone-9.19-phase5-public-cad-cleanup-evidence.md).
The [Phase5 contract matrix](../plans/WORTH-query/milestone-9.19-phase5-closure.md)
records the qualified public boundary, evidence provenance and remaining private gate.

### Native managed Source impact history

Native `authored_managed_source_selector` accepts the actual installed
Source program and full-generation scope; use
`authored_managed_source_history_cursor` with genuine original/selected bases
and the existing staged page lifecycle. This is complete conservative canonical
impact-candidate history, including actual field/whole-aspect no-ops, endpoint
writes and transient membership, unioned with actual physical publication changes.
Existing scalar-valued Struct fields and direct/Reverse endpoint routes are
supported. Shared-row neighbors and disjoint fields on declared field kinds can
remain conservative candidates; membership-only programs omit entity scalar-only
commands. It supplies no exact Query
relevance, READ grant or correction cancellation. Arbitrary scalar-aspect/deeper Source reads, merges and schema/materialization
transitions are not covered. Live envelope
custody is required: deep clone, decoded recovery and journal settlement cannot
recreate sidecar issuance, and missing metadata refuses as
`IncompleteManagedSourceHistory`. See the [Native API contract](../crates/worth-relational/API_OVERVIEW.md#managed-source-authored-impact-candidates)
and [slice plan](../plans/WORTH-query/milestone-9.19-phase4-membership-history-plan.md).

### Qualified managed Source correction

### Native historical Source material receipts

An actual Source observation may call `authored_history_impact` on a genuine
canonical occurrence. The sealed view validates actual Native ownership and
carries affected rows plus funded weak before/after material receipts. Opaque
payload acquisition/use/release occurs outside all runtime/attempt gates; expiry
is conservative. This admits no historical READ. Query's qualified Public
correction consumer interprets this metadata at its outside-guard boundary. See the [Native API](../crates/worth-relational/API_OVERVIEW.md#historical-source-material-metadata)
and [foundation plan](../plans/WORTH-query/milestone-9.19-phase4-historical-candidate-plan.md).

### Retain an accepted physical Store close

Platform workers already inside an admitted kernel can retain its immutable
original cancellation lineage and absolute deadline through
`MapKernelContext::retain_interruption_view(original_lease)`. Use the original
borrowed lease for leased execution or `None` for serial execution. The move-only
`ExecutionInterruptionView` supports `Send + Sync + 'static` ownership, including
sharing the same view through `Arc`; `check_live()` grants no fresh execution,
memory or work allowance. Its admitted backing stays charged until its final
owner drops. See [Execution retained controls](../crates/worth-execution/README.md#original-request-retained-storage).

The Store physical owner can start `PhysicalStoreCloseTask::start(serving)`.
The one owned termination worker consumes the actual serving runtime and runs
the existing close plan. Spawn refusal returns that runtime unstarted.
`poll(self)` returns the same pending task, an actual close outcome, or owning
inspect/reopen-only failure evidence. Borrowed readiness/progress is descriptive.
Consult the original execution request before start and only after a pending
poll; an observed terminal result wins over a late stop. Keep a pending task in
recovery custody rather than claiming the Home remains serving.

Dropping observation does not cancel accepted close. The worker retains its
owners through normal close, including blocking drains and media release.
Spawn, allocation and a finished-worker join have no hard deadline bound. Panic
or lost outcome never proves drainage, lease fate or successful close; retain
any actual outcome and progress for inspection and normal recovery.

### Own an anchored publication one physical step at a time

`AnchoredRecords::start_publication(publication, interruption_view)` admits an
owned publication without starting a worker. Retain its recovery custody
outside a disposable execution result before calling consuming `step`.
`Pending` returns the same operation; `Ready` permits caller preparation of the
next existing batch. Only the final actual receipt describes the selected
anchored value. Admission hashes input and may read the current value; locks,
allocation, I/O and physical scheduling remain cooperative safe points.

Each accepted step registers its actual identity before worker start and holds
its owner's selection/input-memory protection through terminal delivery. The
caller transfers the real existing input reservations into that guard; it does
not issue another budget. Ordinary synchronous `publish` drives these same
phases using its existing Signal deadline. A genuine Execution interruption
view additionally observes the original cancellation lineage and absolute
clock at pre-effect and group seal, without converting to Signal time.

Consuming `stop` permanently removes further advancement. Stopped custody may
inspect, explicitly cancel or settle the accepted step, preserving its actual
prefix/fate. Recovery cannot revive stopped or completed publication authority.
Observer loss does not cancel accepted mutation authority or certify a result.
Terminal descriptions retain facts, not live views, selection guards or Serving.


### Retain an ordered journal publication across an interrupted caller

`physical_runtime::OrderedJournal::start_publication(publication, original_view)`
returns a move-only operation and strong recovery. Move the encoder's existing
`ExecutionMemoryReservation` with `OrderedJournalPublication::with_input_memory`
when present. Store the recovery outside disposable execution results before
calling consuming `step`. `resume` returns the same recovery alongside its unique
Ready or Stopped endpoint; reinstall that recovery before lending the endpoint.
`Recovery::stop` permanently fences advancement. Consuming recovery `resume`
readmits a clean, fully visible actual terminal as `Committed`; descriptive
stopped settlement alone cannot mint that carrier. Poll actual settlement before
consulting a late caller stop. Only Store-issued `OrderedJournalCommitted` carries
an actual selected entry; source/terminal observations are descriptive.
The journal keeps its existing frame, spine, ordering and Signal policy. Reads,
encoding, allocation and short substrate locks remain cooperative rather than
hard real-time. Accepted current-step custody survives observer loss through the
existing physical mutation worker; no World acknowledgment runs in that worker.

### Compose World with an admitted application Home

Applications enter through `WorthQueryApplicationHomeRequest`; Store privately
composes the exact Native owner, InitialEmpty Signal root, Bridge baseline and
World. Fresh opening invokes the initializer once. Journal-only reopen admits
original completion, activation, published World basis and Native history without
seed replay. The same supported program/schema admits a new build UUID without
eager regeneration. See [install or reopen](build-an-application.md#4-install-or-reopen).

One real Store Application mutation lease permits one Directory writer.
Competing Host opens refuse `MutationOwnerContended`; process death frees that
lease for a new opener. The new incarnation refuses prior-open selectors,
retained capability access and provider-session grants with typed
`StaleIncarnation` before disclosure or provider effects. Obtain fresh authority
from the new runtime. An original recorded receipt is data for owner admission,
not a stale live handle or permission to replay a handler.

Fresh Memory and Directory Query publication use the same Native completion
commit after all seed batches and index construction. World genesis selects it.
Installed package/schema digests, the terminal seed receipt and aggregate counts
describe completion; they grant no readmission authority or Memory durable
association. The activation row separately binds the program. Failed Directory
completion retains the original preparation and Home without retrying accepted
seeds. Retired development completion formats return a typed Query recovery
refusal before service, without migration.

Checkpoint calls and thresholds are in
[Use an Application Home](application-home.md#checkpoints); program and schema
changes use the
[Directory development workflow](build-an-application.md#development-workflow-for-directory-homes).

Store Application's `readmit_world` consumes the concrete Native-readmitted
Home and an `ApplicationWorldDefinition`. The private attachment injects the
same actual Native runtime into World and Bridge. The resulting
`WorldReadmittedApplicationHome::world()` borrows existing publication,
branch/history observation, inspection and recovery ports; only Home owns
World's lifecycle. Use that Home's `close` and retain its actual refusal or
recovery custody for retry. Accepted World journal tasks stay in the same
Home custody through physical teardown. Close stops and settles accepted work;
unsettled work refuses close. Terminal indeterminate evidence permits teardown
and reopen, while keeping runtime publication admission fenced.

This lower composition seam requires the actual Native recovery authority and
its complete associated-effect inventory. Failed admission returns
`WorldHomeReadmissionRefused`, retaining the same concrete Home, lease and World
slot; `into_home` explicitly cleans up refused component custody and returns
that Native-readmitted Home. Attached memory bootstrap, legacy publication and
branch mutation doors refuse before effects. Query's closed
`query_publication_home_binding(expected)` selector admits the actual live owner
and exact process identity, then checks its retained Home binding. Only genuine
memory ownership returns `None`; unavailable, foreign or inconsistent ownership
returns its typed refusal before any I/O. Publication still authenticates through
its original effectful preparation doors.
Live directory preparation abandonment retains its original World and Query
custody and offers `Inspect` plus `ReopenRequired`. Its live release/continuation
also returns `RuntimeWorldRecoveryDenial::ReopenRequired`; neither a zero effect
count nor an empty live inventory proves no effect. End current Home/process
ownership and reopen under Store's mutation lease. The closed pre-service D8
recipe supplies the actual Native recovery authority to World's complete
associated inventory admission before reconciliation, including empty World
journals. That authority checks its exact runtime; it is historical recovery
evidence, not a live publication fence. Recovered custody keeps its distinct
durable-before-live disposition operations. Query admits its actual original
key/intent/affinity before service; retry returns distinct recovered
`ProductUnpublished` custody. Inspect its original Native meaning and predecessor,
then use the fresh recovery claim's `continue_original_in_request` for the
original occurrence, or the existing release route for durable release. Neither
runs the handler again. Pending/refused outcomes retain that same owner. A
committed `Continued` permits original continuation and forbids release after
reopen; it is never appended twice.

World lifecycle `close(request, &actual_owner)` uses the caller's original request, nonwaiting
admission, and the existing publication frontier. Before sealing, contention or
interruption preserves Open. After sealing, the same retained task owns each
extracted head, its populated history slot, retirement phases and report;
interruption preserves Closing. Ordinary weak ports stay unavailable while the
close-only weak port can retry that same task. Its authentic same-owner borrow
keeps the actual root alive through return; a foreign owner is refused without
weak upgrade or root cloning. Unresolved business, pending
bootstrap and owner-created component retirement custody refuse before sealing.
This minimum also refuses Directory custody without a qualified durable handoff;
it does not claim full request-aware Home or Native snapshot cleanup.

The consuming `seal_world` retains the actual World close report and advances
the same World-owned result cleanup before dropping World. Initialization uses
original-request checks and trylocked constant-size Closed/catalog admission.
Each cleanup advance visits one sealed history slot or advances Native's genuine
original-result retirement task with the actual Home Native owner borrowed.
Busy, stop, Native refusal and observer loss retain the same cursor, result and
original release-cell custody; counts describe observed Native Complete outcomes.
Recovered publication capabilities never become synthetic live result tasks.
Final World/Bridge/Native destruction, materialized Native cache custody and cold
capability retirement retain their separate contracts; this is not full Home D11. A refused seal
retries through `try_seal_world`. Host can then release its Query observations
before `finish_close` attempts Native teardown. Shared conditional assembly
custody returns `WorldCompositionRetained` in the same Home recovery object;
retry uses actual ownership admission and runs conditional cleanup outside its
assembly lock. A sealed World never resumes Serving.
`publication_port().begin_durable_bootstrap_root(request, creation, native_basis,
signal_basis)` validates the actual current Signal owner and supplies the same
private Bridge's baseline. Its retained bootstrap can be advanced through
`advance_durable_bootstrap_root(request)`. The existing bootstrap state keeps the
original pre-install history, pins and branch cell across pending calls. World
artifacts require Native's explicit recorded component, Signal's owner-admitted
authored source, Bridge's versioned registered-source baseline and the selected
branch's actual program revision. Unsupported versions and missing owner fields
refuse with typed reasons. Root installation follows the actual
sealed journal acknowledgement. The filesystem Home court covers this bootstrap,
ordinary Relational-only publication and exact World-owned result snapshot
cleanup. Undelivered publication refuses Home close before teardown; recover
its original delivery through `recovery_port().recover_performed` and consume it
before retrying. Independent Native reads retain their own close obligations.

Directory Homes admit Signal's [authored owner](../crates/worth-signal/README.md#standalone-authored-owner-readmission)
before reconciling every World branch. The selected Complete image retains
definitions, topology, branch generations and issuance bounds. Query serves
the actual durable owner and per-branch fresh Bridge projections. Derived
values start cold under both the same and a changed build.
Conditional definitions retain complete provider protocols, versions and
parameters in Signal transitions. Fresh `BridgeAuthoredInstallationBindings`
rebuild executable providers, branch-local indexes, lowering registry and
retention ledger. `bind_conditional_definition` installs authored membership
without temporal runtime custody. Signal-only and mixed publications consume
their original `WithSignal` preparation; their occurrences retain exactly the
owners that acted. Public durable sibling creation inherits the source's exact
Native root and authored Signal state, with its original fork association.

Graceful close/reopen and a quiescent kill preserve published authored state
and committed receipts without executing either effect again. Foreign owners
and unknown codec versions refuse with typed reasons. Unresolved live
unpublished custody refuses close. After an unclean end, reopen continues a
Native effect without its World occurrence as recovered `ProductUnpublished`
custody and readmits a Signal effect with its recorded open; a Signal effect
with no recorded open (damage only) refuses before service with
`WorldReadmissionDenial::OrphanSignalAssociation` (D18 `UncleanRecoveryUnsupported`
has been retired). Pending settlement and resource/temporal
runtime recovery follow the Track C1–C3 Directory Home recovery contracts.
Writeback diagnostics remain process-local and never substitute for durable
owner evidence. See [derived recovery and Home composition](build-an-application.md#current-durable-home-composition-boundary).

World's durable open retains its original identities and one Native preparation,
and its prepared wrapper executes through `execute_durable_without_signal`.
The original occurrence backing is admitted before Native effects, then filled
only with the original settled receipt, position and artifact digest. Actual
journal selection authorizes the same cell's live CAS; pending retains the
original ready custody and capacities. Attached checkpoint
refuses `WorldSectionRequired`; close reports that checkpoint failure. Native-only
reopened Home checkpoint also refuses before capture when actual World journal
heads exist. This presence check grants no World proof from empty streams;
already-accepted checkpoint recovery still settles and actually acknowledges
its original task before Native close admission.

Cold readmission prepares every recovered World branch and its ordered
occurrence chain. Each occurrence admits its exact original owners; Signal-only
history inherits Native's predecessor, and mixed history retains both actual
successors. Later advancement does not replace either historical source. World validates the actual journal
positions, payload digests, association and recorded Native evidence, restores
the original durable identities and head generations, and issues fresh local
owner custody. `observation_port().readmitted_publication` takes a Foundational
`DurableCompositeCommitIdentity` as lookup data and returns an owning protected
view of that original occurrence and Native semantic result. It exposes no live
`CommitResult`, snapshot, timing or `Performed` delivery; Native semantics do not
reconstruct arbitrary application return values. Native source-backed recovery
also reconstructs the exact predecessor and unpublished effect;
`inspection_port().recovery_page` exposes a Recovered
row, `recovery_port().inspect_recovered_effects` claims its original identities,
and `release_recovered_effects` durably records release before dropping the real
Native capability. Pending or refused release returns the same custody.
Released artifacts require explicit no-effect evidence or the complete original
Native receipt, position and digest, checked against Native's actual inventory
on reopen. The real filesystem child-process court kills after Native durability
before the World occurrence, reopens and releases the original custody, then
reopens with the same unmoved product head. The ordinary occurrence filesystem
court additionally publishes twice, advances Native again, closes, reopens both
historical semantic results and the original product head, then reopens again.
Its bounded history-capacity control retains the actual partial catalog,
admitted Native capabilities and same Home lease until explicit cleanup. The
existing kill child also covers a later unpublished Native effect whose exact
World predecessor is generation 2; release and second reopen preserve that head.
Multiple-branch readmission, recovered continuation, general Signal/Bridge state, Host retry and World
checkpoint coverage remain required for phase completion.
See [Milestone 3](../plans/database-foundation/milestone-3.md)
and the owning [Home attachment](../workspaces/worth-store/crates/worth-store-application/src/world_section/readmission.rs).

### Read one protected physical checkpoint cut

Use `ServingPhysicalRuntime::try_records_for_checkpoint(original_request)` to
retain one actual reader without waiting on capture locks. Store owner adapters
then use `AnchoredRecords::open_payload_from` and
`OrderedJournal::{head_position_from,describe_entry_from,open_payload_from}`
with that same reader; `describe_entry_from` reads funded header metadata, not
verified payload bytes;
newer physical roots cannot expand its selected anchor or journal heads.
Payload streams retain the same request and stop after a refusal. Only actual
verified EOF validates payload bytes; pre-EOF sizes and coordinates are
metadata. Anchor EOF additionally validates the full anchor-record SHA. Consuming
`into_verified_membership(original_reader)` then moves both original resources
into opaque, cheaply Clone `AnchoredRecordReadMembership`. Controlled open
pre-reserves its fixed Arc metadata before I/O and table growth; conversion
performs ONE already-funded allocation, with no fresh request consultation.
Refusal returns both same resources. The table and metadata grants remain
inside its PRIVATE shared allocation; no public Arc/Weak/unwrap exists.
`validate_read_membership` checks its owner, original root and live protection.
`open_read_member` selects an actual table index in O(1), and journal
`head_position_from_read`, `describe_entry_from_read` and
`open_payload_from_read` use the same private reader. No latest-root recapture
or raw-reader getter participates. Generic disposal is unbudgeted.
For request-aware release, consume that exact membership with `into_retirement`,
then advance its `AnchoredRecordReadRetirement` against the ORIGINAL Serving
owner and original request. Foreign affinity and Busy/stop preserve the same
task. A nonlast local share releases only itself; a unique backing discharges
its actual EOF frame, operation reservation, C.10 references and lifecycle
counts in retained stages. `into_retired` yields inert original data and grants
for explicit unbudgeted `reclaim`; retain them through actual physical close.
This component does not retire another reader, Native, Query or a whole Home.
Historical journal linkage uses protected physical identities and frame
integrity, with no transitive journal-hash promise. Callers admit their own
payload storage and perform I/O outside logical reservations. This physical
producer grants no World reconciliation, Native complete-history image or Home
close authority. See [protected physical reads](../workspaces/worth-store/crates/worth-store/README.md#protected-physical-reads).

### Prepare an initial Signal stop under actual World close admission

Platform composition uses the original owning Signal runtime's
`try_prepare_initial_empty_stop` and the actual World owner's
`try_prepare_close_admission`. Signal preparation is reversible; World guard
Drop preserves Open. After Signal preparation succeeds, infallible World
`begin()` commits the existing close task before owner gates release. Signal
commit retains its original stopped allocation until explicit unbudgeted
reclaim. These owner primitives neither invoke general Signal cleanup nor
certify Bridge/Native/Store or full Host close. See the
[Signal owner workflow](../crates/worth-signal/README.md#retain-an-initial-empty-owner-during-composite-close)
and [World lifecycle](../crates/worth-runtime-world/README.md).

Before supplier preflight, World owners can use
`try_preflight_close_admission(original_request)` for a task-free observation of
the same actual admission gates. It releases every guard before returning;
final preparation reacquires the gates and validates the history frontier.
The actual close task retains its original-request metadata funding, and an
allocation refusal preserves `RuntimeWorldCloseDenial::Execution` rather than
being collapsed into cancellation. These are owner-component guarantees, not
qualification of consuming Query, Directory Native or full Host retirement.


### Read original Native bytes from a protected source cut

Native `RelationalDurableReadProtection` binds the original provider allocation
and frozen canonical/transition heads. Store recovery uses one physical reader
and its verified selected member table; owned reads admit the original request's
exact byte output before growth and require verified EOF. Unsupported providers
refuse without legacy `Vec` fallback. The ordinary protected source assembly
feeds existing Native frame and semantic readmission. It does not certify a
Complete checkpoint or fund recovery-plan/decoded-transition collections. See
[Native protected source reads](../crates/worth-relational/README.md#read-an-original-protected-source-cut)
and [Store provider ownership](../workspaces/worth-store/crates/worth-store-relational/README.md#protected-native-source-reads).


### Export the original Memory publication artifact

New Native Memory publications retain their original v4 artifact in the existing
residency cell, admitted under the actual publication request before head/position
cutover. The existing `canonical_commit_artifacts` iterator verifies and shares
those bytes rather than encoding another frame. Legacy authoritative tuple
length/digest observations are unchanged and no longer retain tuple bytes.
Memory publication pays the declared frame encoding/verification cost. CHK18
capture uses those original frames alongside protected Journal or selected-member
bytes, retaining complete indexed canonical coverage. See
[original Memory frames](../crates/worth-relational/README.md#retain-original-memory-publication-frames).


### Read covered canonical history from selected Native members

CHK18 serialized checkpoints require a complete ordered inventory of original
artifact v4 members. Covered head, historical, component and associated-effect
admission use the selected member directory and actual protected reader rather
than covered journal bytes. Uncovered tails keep their ordinary recovery path.
Original-request artifact export remains lazy and shares retained Memory frames.

The same prepared Home attempt retains interrupted placement transfer and old-read
retirement; cadence advances after required acknowledgement completes. Initial
selection guards and original source affinity remain in force. New scalable
owners retain their own request reservations; this does not qualify Complete,
service-free bare reconstruction or whole-provider close. See [selected canonical
history](../crates/worth-relational/README.md#canonical-checkpoint-members)
and [Store selected replacement](../workspaces/worth-store/crates/worth-store-relational/README.md#replace-selected-canonical-backing-in-the-same-home-attempt).

### Preserve original Native data when opening a new Home

Directory Host opening uses Store's actual physical new/existing disposition.
A genuinely new Home retains the original Native runtime and its installed
schema data through first admission; the existing-Home route reconstructs
Native from durable sources. An empty existing Home never becomes a fresh
initialization opportunity. Query index registration and fresh World attachment
consume the same original Native receipt. Source and preparation refusals keep
the actual Home custody so cleanup or retry acts on that owner.

Applications continue using the Host Home request. The restricted Native and
World admission ports are platform composition surfaces. Public Host opening
returns after genuine bootstrap publication, so its first manual checkpoint
is post-bootstrap. This fresh-data contract does not qualify selected Complete
Home reconstruction or physical Directory close. See [Native fresh admission](../crates/worth-relational/README.md#admit-the-original-fresh-home-source)
and [World fresh attachment](../crates/worth-runtime-world/README.md#attach-a-genuinely-fresh-home).

### Read the Bank current account roster through a managed Source

Bank's `queries::current_accounts()` is a current-only managed Parent over the
unchanged v1 account-discovery binding. It uses the actual principal mapping and
`DiscoverOwnAccounts` ability, with personal ownership, authorized-user and
business-owner paths deduplicated by account. The existing `queries::accounts()`
and its pinned reads retain their contract. All-account output visits every
matching Source row; this does not claim selective pruning or continuation.
The Bank contribution installs its finite provider through the ordinary
configuration owner. Actual grant/revoke and creation maintain stable occurrence
slots without rebuilding warm roots. See the [Bank declaration](../workspaces/worth-query-bank-world/crates/bank-domain/src/queries/current_accounts.rs),
[provider](../workspaces/worth-query-bank-world/crates/bank-server/src/application_definition/current_accounts/provider.rs)
and [ordinary receiver courts](../workspaces/worth-query-bank-world/crates/worth-query-bank-court-external-rail-server/tests/worth_query_bank_court_external_rail_server/server/ordinary_reads/current_accounts/mod.rs).

Bank account activity accepts recorded original receipt data through
`BankAccountActivityRequestForPrincipal::historical_original`. It uses Query
`at_original_receipt` with fresh authorization and bounded current owner history;
receipt data cannot recreate a performed owner or revive unavailable history.

## Native Signal owner facade

Platform integrators can import `Recipe`, `KeyedRecipe`, and
`KeyedRecipeInstance` for recipe definition and binding, `ObservationPolicy`,
`ObservationListener`, and `ObservationHandle` for managed observation, and
`AsyncCapableNode` and `OutputEquivalencePolicy` for node contracts directly
from `worth_signal::facade`. Graph and runtime diagnostics expose
`NodeExplanation`, `GraphMetrics`, and `RuntimeMetrics` through the same facade.
See the [Signal owner facade](../crates/worth-signal/src/facade.rs).

## Browser signal facade

The JavaScript `worth-signals-wasm` facade declares browser endpoint resources.
[Route authoring](../crates/worth-signal-wasm/docs/api-reference/route-authoring.md)
includes explicit `PATCH` transport for update semantics, with canonical request
identity and mutation-response reconciliation proofs. This is the browser signal
package surface, separate from the native query facades indexed above.

## Home storage, topology and lineage inspection

- Store composition can borrow `storage()` from a readmitted Directory
  application Home for bounded Store blob access, request-funded reclamation,
  and integrity scrub windows. `storage().frontier_retention()` exposes whole-Home
  pins from the same physical Store. `capture_and_pin_frontier_in` and
  `expire_lease_in` use the caller's request for each durable pin transition.

- Query Host exposes the installed owner through `home.storage().frontier_pins()`.
  Use `pin` and `expire` for request-funded transitions, `read` for a
  fresh reader loan, and `list` for a bounded examination of the current
  pin table. Pass the page's `next_after()` to continue, including on a
  page with zero frontier pins. Directory pins survive reopen.
- Close a replaced branch with `home.branches().close_branch(branch)`.
  `archive` keeps the exact World head of an inactive branch, and
  `observe_archived` retains that head for inspection or an independent
  `fork_retained_branch`. A workspace gesture's `product_ref()` is
  issued by World from its original retained source.
- Use `home.inbound().observe_terminal(source, correlation)` to inspect
  a performed inbound completion under its installed verifier. Use
  `session.audit().explain_reuse::<Binding>(original)` for the supplier
  evidence on a freshly disclosed query observation. Directory history
  occurrence references use the same persisted Home key after reopen.
  An audit reader can retain bounded, live history positions in a
  `session.audit().history_continuations::<History>(capacity)` registry.
  `start_record_history` opens an exact basis. `continue_record_history`
  consumes the page's continuation after freshly admitting both grants.
  Drop the registry or discard a continuation to release its pinned basis.

- Call `home.inspect_retained_storage()` or `home.inspect_retained_storage_with_scope(scope)` to census resident authoritative
  storage. It reports current, held, reclaimable and catalog bytes. The same
  settled publication snapshot reports logical bytes summed per live branch
  and unique physical bytes across those branch roots. Both sharing totals
  exclude catalog bytes. Cold owner storage or unsettled publication can
  refuse the census.
  [Home diagnostics](../workspaces/worth-query/crates/worth-query-host/src/application_home/runtime_diagnostics.rs)
- Use `connectivity::WorthQueryConnectivityRequest` with an installed query
  that discloses a complete, direct self-relation slot and admits its row
  presence, count and ordering influence. `inspect` reads the session head
  and `inspect_at` reads a session snapshot. Neighbors, breadth-first order
  and components describe the undirected graph induced by the query's
  disclosed roots. Keep the result-set observation for vertex membership and
  the vertex observations for adjacency revisions, including empty lists.
  `session.graph().closure(..)` returns the reflexive transitive set of
  the disclosed directed relation and refuses when the walk bounds prevent
  a complete result.
  [Host connectivity](../workspaces/worth-query/crates/worth-query-host/src/session/connectivity.rs)
- Use `audit::WorthQueryEntityLineageRequest` with a typed entity history
  declaration and the subject and metadata grants. `resolve_at` selects
  lineage through the pin's reachable ancestry. Resolved identities belong to
  the disclosed subject cohort. `compare_preview_to_main` independently
  admits both exact commits and reports added, modified and deleted entity
  projections. For comparison, use an unfiltered subject read with flat
  fields and declare their Preview influence. The comparison reflects changes
  to selected entity generations and disclosed row values.
  [Host audit](../workspaces/worth-query/crates/worth-query-host/src/audit/entity_lineage.rs)

## Platform diagnostic lineage readers

Platform owners use Native's `immutable_lineage_node` for semantic immutable
node DATA with its actual page lease, or `lineage_node_at_observation` for an
entity association in an admitted observation. Neither grants mutation authority.
`discover_authored_lineage_history` and `discover_authored_record_history`
return branch-authored replacement history at an unchanged publication cut; they
are distinct from selected-observation ancestry. Ordinary discovery retains the
existing collection policy. `DurabilityAccess::external_canonical_source_availability`
reports actual port presence, without validating artifacts. These are platform
facade observations; applications continue through Query's two audience facades.

A platform owner preparing materialization suspension may inspect
`RelationalMaterializationSuspensionCompletion::source_records()` before
publishing. It borrows the original prepared manifest as DATA; the actual
publication result is still required to complete suspension custody.

### Native merge history contributions

Platform consumers can call `runtime.merge().inspect_planning_scope_with_contributions(request,
owner_bound_request)` through `worth_relational::facade::merge`. The immutable
`RelationalMergePlanningObservation` retains the shipping planner's actual
originals and exposes per-record target/source contributing `CommitId` iterators
alongside the existing artifact. Bind the request with
`runtime.bind_merge_planning_request`; this observation grants no merge-parent
transaction admission or publication authority.

### Native original input attribution

Platform owners may borrow `CanonicalCommitEnvelope::original_input_observation`
through `worth_relational::facade::history`. It exposes the actual original
prestate/result schema carriers, cascade/adjacency/cross-context policies and
optional introduced-schema observation. Whole-observation equality includes
the complete introduced schema; digest equality alone is insufficient. The
view borrows its immutable envelope, performs no loading or schema copying,
and grants no currentness, schema installation or readmission authority.
Its schema view exposes stored carrier/root/descriptor metadata without a wire
constructor. Applications continue through Query's two audience facades.

### Original dispatch lookup by correlation

`WorthQueryPrimaryGraphApplicationRuntime::observe_committed_dispatch_outbox_by_correlation`
uses an advancement phase and a Query correlation from the emitted outbox. It
returns read-only evidence after checking the exact original Native row and World
publication. Directory Homes rebuild recovered correlation selectors before
service. Reading one does not contact the external owner or recreate a live receipt
or fresh delivery. Missing, ambiguous and unavailable sources return typed denials.
Inbound completion remains separately admitted by its custody requirements.

### Embedded Bank rail completion verification

`BankRailCompletionServerInstallation::estate_verifier` exposes the actual Bank
completion verification mechanism as an owned Query verifier. It keeps the
configured public key, audience, source, epoch, protocol and expiry checks.
Install it through the embedded Host's declared operation; raw callback bytes
cannot replace any of those bindings. The Bank HTTP route uses the same factory.

Directory dispatch, inbound custody and recovery claims support graceful
close/reopen, quiescent kills, and real-kill recovery of in-flight external
dispatches, inbound duplicate callbacks across kills, and R14 rail state loss
on the declared Directory Home courts (C3.5). The Bank rail courts combine
actual Home readmission with the real external rail, its read-only
reconciliation inquiry, and its independent consequence ledger. Full
Bank-server restart and broader crash-certification windows (C4–C5) remain
uncertified.


Original producer DATA can be read through `DecisionReader::original_observation`
under separately declared `ORIGINAL_READS` and fresh READ authorization at the
admitted original C. `PREDECESSOR_READS` and `predecessor_observation` still read
exact prior publication consumed inputs. Both use the readonly `BeforeDecisionReader`
fields/content/relations and descriptive basis version; neither lends mutation
targets or promotes old data to Current. Original C values do not become D-current
expectations. Actual Initial/no-prior output may omit an old own image; Preserve
requires genuine old data. The producer's WRITE permission does not grant READ.

### Compose directly with the Bridge runtime facade

Platform composition can pass an admitted `BridgeRoutePlanningPolicy` to
`RuntimeBridge::route_with_policy` or `plan_envelope_with_route_policy`.
Operational policy disables route record retention and replay by default.
`RuntimeBridgeBuilder::with_conditional_retention_budget` sets the limits that
the conditional owner uses at installation.

Use `RuntimeBridge::subscribe_scoped_publications` for native publication
wakes selected by `BridgeLiveTouchScope`, and `observe_scoped_touches_after`
for a bounded read of the same coordinates. A gap requires a fresh snapshot.
`scoped_recipe_owner` attaches managed projections to the installed Home's
Signal custody and subscribes them to that branch's touch feed.
[Native touch subscriptions](../crates/worth-runtime-bridge/README.md#native-touch-subscriptions-and-signal-custody)

Pass the existing Relational and Signal branches in a `BridgePreviewBranchBinding`
to `RuntimeBridge::begin_preview`. A live preview's `compare_to_main` materializes
the selected main head and the pinned preview with the same read packet.
A preview observer can admit a liveness guard until the session closes.
Subscription discard and readmission use a captured lifecycle residue envelope.

`BridgeTruthViewEvaluationRequest::for_historical_commit` selects a commit reachable
from the supplied branch's admitted head. With the Native Relational source,
Bridge pins the retained commit root for materialization and reads it under the
caller's execution request, including after newer commits advance the branch.

For the Bridge-owned Signal source runtime, `register_signal_recipe` and
`bind_signal_recipe` retain the recipe family and key. Set the mapping's
comparator with `BridgeMappingRegistration::with_version_comparator` and
install its recipe with `register_mapped_signal_recipe`. Observe a bound recipe with a Signal `ObservationPolicy`, invalidate native
`ChangedRegion` values, or capture prior Signal value evidence as part of an
ordinary evaluation transaction with a live, ready wake. The same source
runtime admits keyed and interior async capabilities and reports hierarchy
cancellation. To release a live async lowering on a long-lived Bridge, call
`RuntimeBridge::unregister_async_source_declaration` after its active request
settles. A later admission installs a fresh Signal node.

Managed clocks accept a `BridgeTemporalCondition` and use Signal's initial
schedule and interval regeneration. Owned request-response declarations can
carry all twelve Signal resource policy families. The standard async writeback
entry accepts admitted completions and classified supersessions. It returns
the supersession evidence before staging any mutation.

### Disclose a Query denial to an operator

Import `Reportable`, `ReportProjection` and `DiagnosticDetail` from
`worth_query_host::facade`. Project a reportable denial with
`denial.to_operator_report(DiagnosticDetail::Redacted)` at an external
boundary, or select `Standard` for the owner's static summary. Read
`denial_class()` and `disposition()` from the resulting `OperatorReport`.
A retry disposition carries its `RetryHint`. See
[Boundary denial reports](coding-guidelines/diagnostic_reports.md).


### Query registration, shaping, and ordered reads

| Need | API | Contract |
| --- | --- | --- |
| Register one typed query and its request binding | Implement `ApplicationQueryRegistration<Schema>` and use `schema.query::<Q>()` | Standalone query definitions have their own installed identities. They can change independently of the schema revision. |
| Build an optional typed filter | `FilterExpr::<Query, Entity>::when_some(parameter, column, comparison)` | The comparison reads the selected column only when the optional query parameter is present. |
| Shape disclosed query rows | `request.query(intent).query_summary(...)`, `query_rollup(...)`, and `query_derived(...)` | One admitted execution funds row traversal and retained result storage. Rollup folds each group in query order and returns groups in key order. |
| Read a correlated expression on one result | `request.query_with_context(intent)` | Exactly-one reads retain the context from the Native projection before the application result projector runs. |
| Key a stock ordered index on a nested field | `WorthQueryOrderedChildKey::new(relation, field)` | The selector follows a declared to-one result relation. An absent optional relation contributes no key. |
| Read a checked ordered fold in an invariant | `context.managed_index(&prepared)?.proposed().fold::<Summary>()` | The checked Source tree supplies the fold on the same observation. An empty tree supplies the provider's declared identity. |
| Require a verified managed-index footprint | `setup.managed_index_provider::<I, _>(provider).require_verified_footprint().install()` | Installation checks the compiled Parent contracts for that index. |
| Choose a managed-index watch queue and wake | `request.query(intent).with_watch_delivery(options, wake)` | Ordinary and governed watch openings carry the policy and wake into Bridge. |
| Fire a managed throttle at the start of its window | `TemporalConditionSpec::throttle_leading(window_nanoseconds)` | The first input is due immediately and inputs inside that window are suppressed. |

### Query declaration derives

- Declare nominal record columns with `Row::COL.field`. Use `columns_only` on
  legacy-shaped record declarations that would otherwise emit top-level
  field aliases. The same selector works in `field = Row::COL.field` on a
  projection and in query and action scope attributes. `WorthQueryOneOf`
  lowers unit or named-field cases to an exclusive fragment group.
  `WorthQueryEdit` validates typed field patches
  before returning an `EntityEdit`. Mark a nested `Option<Record>` as
  `optional_record` so a patch can replace or clear that occurrence together.
  Declare `access(writes_optional_records: [Row::COL.field];)` on the action to
  grant just that occurrence's columns and presence marker. Observe the
  record through the decision reader before applying the patch.
  [Task board reference](../workspaces/worth-query/crates/worth-query-decl/src/gate_zero/todo_app.rs)
  [Installed optional record court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/domain_refusal_dx/optional_record.rs)
- Declare finite case names, projected domains, derived relations and component
  sets using the corresponding derives. `WorthQueryInvariant` requires
  `groups(...)`, a nonempty `reads(...)` closure, and explicit applicability. `WorthQueryFeature`, `WorthQueryProgram`
  and `WorthQueryDerived` use the existing declaration contracts.
  [Generic CAD reference](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/gate_zero_cad_feature.rs)
- Import typed expression authoring through `worth_query_decl::facade::expressions`.
  Declare portable operation or workflow conditional-node references with
  `worth_query_conditional_node!` through the same facade.
  [Declaration facade](../workspaces/worth-query/crates/worth-query-decl/src/facade.rs)

- Project a required field of the incoming edge with a row's
  `#[worth_query(relation_field = EdgeColumn)]`. The Gate 0 court builds the
  query, its managed index and the invariant together. The
  `observed_rows(index = Index, entity = Entity)` clause registers the
  source association and exposes the typed delta method. The source audience
  must be covered by both the read closure and applicability. Use
  `reads_typed(entity(Entity), relation(Relation), column(Row::COL.field))`
  to derive the closure from typed selectors. The court checks declaration
  acceptance and refusal for the missing edge audience.
  [Edge and observed rows reference](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/gate_zero_edge_payload.rs)
- Add `audit_history` to derive a history binding for the query's exact subject
  read, with its own `history` identity in the query namespace. Supply the
  history target, aspects and metadata disclosure when
  defining the audit query. Use `authorize(Ability)` on an action to declare
  and register the same ability requirements from that derive. The installed
  ability's rule controls admission. Use `principal_only` for an ordinary
  `Home<P>` action that needs a current authenticated principal and the
  action's declared scope.
  Installation refuses combinations with ability or capability requirements.
  [Query derive examples](../workspaces/worth-query/crates/worth-query-decl/src/unified_query_derive_contract.rs)

- Use `source_scope = ordered_predecessor(Relation)` to require that exact
  stored predecessor in an ordered managed-index source. Use
  `child_key(RelationSlot, KeySlot)` in a stock provider's key to follow a
  declared to-one child. Both forms use the installed Source's existing
  membership and projection contracts.

- Set `delivery_mode` on `WorthQueryAction` to choose its declared completion
  contract. `composition(Instance, Feature)` generates the typed action
  selector for that occurrence.
  [Action derive example](../workspaces/worth-query/crates/worth-query-decl/src/derive_contract.rs)

- Declare a `summary(summary = Type, identity = Value, fold = Fn)` or
  `rollup(summary = Type, identity = Value, fold = Fn, key = Key, group_by = Fn)`
  on `WorthQuery`. The derived `summarize` and `rollup` methods run the
  installed query and shape its disclosed rows under the same request.
  [Board collection court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/macros/journey.rs)

### Pending derive clauses

- `owned(key = ...)` needs Native enforcement of child-key uniqueness within
  each owner.
- `produced_by = Op` needs an operation-specific `HistoryRefValue` result slot
  governed by the row's disclosure contract.
- Writeback family and explicit no-op clauses need the Host adapter to enforce
  the declared family and no-op policy on the Bridge request.
