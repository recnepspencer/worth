# Capability Index

Use [Features & Capabilities](../features.md) for a plain-language map of the platform and
this index for exact API entry points. When you add a public capability, update
both documents in the same change.

Start with the capability you need. Use `worth_query_decl::facade` to declare
your model and `worth_query_host` to open and run it. The Host's public
`facade` modules supply the types used by its handles.

- [Home and Session entry points](#task-index)
- [Declarations and packages](#declarations-and-packages)
- [Compiled examples](#api-reference-and-examples)
- [Known gaps and media limits](#known-gaps)

## Task index

| Network capability | Public entry point | Evidence |
| --- | --- | --- |
| Serve a Query Home over HTTP | Build a `WorthHttpRouter` with typed action and query routes. Configure `HttpAuthenticator` or `AsyncHttpAuthenticator` to verify headers before body collection. Use `WorthHttpServer::builder_shared` when background workers share the Home, then drain HTTP with `handle().graceful_shutdown`. | [Serve a REST route](build-a-web-service.md#authenticate-and-serve-a-rest-route) |
| Receive a governed inbound envelope | Bind the installed Query verifier with `with_inbound_verifier`. Use `route_inbound` for JSON receipts or `route_inbound_with_responder` for protocol-specific responses. Use `allow_unauthenticated` when the envelope verifier owns authentication. | [WORTH HTTP](../workspaces/worth-net/crates/worth-http/README.md) |
| Subscribe over SSE or WebSocket | Use `route_live_sse` for one whole-result query. Register `websocket_query` and `websocket_observed` sources before mounting `route_websocket` to multiplex updates. | [Subscribe over SSE or WebSocket](build-a-web-service.md#subscribe-over-sse-or-websocket) |
| Serve a scoped live projection over mTLS | Use `MtlsServerConfig` and `MtlsPrincipalMapper` with the native `WorthHttpServer` builder. Register `ProjectionRoute` with `route_stream` and supply the installed query that admits the mapped principal before decoding. | [Projection wire courts](../workspaces/worth-net/crates/worth-net-courts/tests/projection_wire.rs) |
| Read and renew a leased projection | Use `WorthNetClient::open_projection` and `ProjectionStream::read`. Reopen with `ResumeFrom(cursor)` while the view is current. On `Lagged`, reopen with `FreshSnapshot`. Read from the cache only during a live lease. | [Projection cache courts](../workspaces/worth-net/crates/worth-net-courts/tests/projection_cache.rs) |
| Run the network and maintenance under one drain fence | Start `WorthNetDaemon` with a local-process principal and a `DaemonPumpPolicy` for the installed schedule binding, observed keys, and recovery work. Use `wake()` after changes from application-owned sources that do not commit. Call `graceful_shutdown` to fence admissions and drain the workers. | [Daemon entry point](../workspaces/worth-net/crates/worth-net/src/daemon/pump.rs) |

Open `Home<P>` with `HomeConfig` and an `InstallableProgram`. Choose
`open_memory` for process-local state or `open_directory` for retained state.
Check `open_disposition()` before deciding whether a directory was created
or reopened. An application with outbound effects names their transport with
`WorthQueryHomeConfig::with_external_effect_transport(transport)` or
`WorthQueryApplicationHomeRequest::with_external_effect_transport(transport)`
before opening. Obtain a `Session` with `home.session(principal)` using an
authenticated principal, or `home.local_session(..)` for the local process;
`session.principal()` lends that proof to calls such as forks and reviews that
take one. Use `session.run` for an action, `session.query`
for disclosed rows, `session.read` for a derived answer and `session.snapshot` to
read several queries or derived answers at one pinned committed basis. On shutdown use `home.retire(policy)`. A refusal
retains the owner and offers `retry(policy)`. See [Use an Application Home](application-home.md).

Store integrators who own a physical runtime can use `ServingPhysicalRuntime::begin_shutdown`
to fence admission, then `finish_shutdown` to drain active calls and release directory custody.
Use `FlushAndClose` for a clean durability close or `ImmediateFenceClose` to stop without a
checkpoint flush.

### Home handles

| Handle | Tasks and entry points | Guide |
| --- | --- | --- |
| Encrypted secret fields | Declare `#[worth_query(secret, kms_scope = "scope.name", read_secret_ability = ReadSecret)]` on a branched `SecretField<T>` column. Pass a provider through `HomeConfig::with_kms_provider`. Give a `SecretInput<T>` to `CandidateWriter::initialize_secret_field` or `write_secret_field`. Use `session.secrets().reveal_field(&read_question, column)` for explicitly authorized disclosure. | [Secret fields](../features.md#envelope-encrypted-secret-fields) |
| Secret key rotation | Configure `InstallableProgram::secret_rotation_authorization()` with the global `RotateSecrets` ability and the scope's global key column. Activate the new version with the provider, then call `session.secrets().rotate_scope_keys(&scope, version)` at each serving branch head. Keep the old versions while retained revisions still need them. | [Secret fields](../features.md#envelope-encrypted-secret-fields) |
| `Home<P>` | Use `on_commit(..)` to learn of every commit while its guard lives. Use `checkpoint(policy)`, `inspect_checkpoint(policy)` and `recover_checkpoint(policy)` on a Directory Home. Read the last Bridge evidence through `explain_last_bridge_action()`, `explain_last_bridge_route()` and `explain_last_bridge_evaluation()`. Read `active_branch()` and `retained_workflow_spec::<Spec>()`. A refused `close_with(..)` keeps the program type: its `HomeCloseRefused<P>` and the whole refusal both `resume()` as `Home<P>`. `retire_with_backoff(policy, timeout)` waits out an in-flight owned call with bounded backoff. An open refused for an operation without an authorization contract names it in `missing_authorization_contract()` and its `user_summary()`. | [Checkpoints](application-home.md#checkpoints), [viewport observation court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/unified_hard_dx/viewport_observation_court.rs) |
| Diagnose a retained record format on refused Directory Home reopen | Use `home_refusal()` on the directory-open denial, call `refusal.phase().checkpoint_recovery_denial()`, and match its `native_recovery_cause()` against `checkpoint_recovery::RelationalRecoveryStop::Durability`. The `RequiredRecordFormat { record, found, required }` class identifies the codec owner's declared record family and both versions. A `native_envelope` codec declares them through `CanonicalDocumentCodec::FORMAT`. | [Directory Home reopen court](../workspaces/worth-query/crates/worth-query-court-decl-host-integration/tests/worth_query_court_decl_host_integration/host/application_home/reopening/record_format.rs) |
| Upgrade a Directory Home while preserving its authored Signal definitions | Open the successor with `WorthQueryApplicationHomeRequest::with_program_transition(..)`. The successor prepares its declarations, dependencies, and provider bindings before the transition reserves an intent. A breaking runtime-authored definition returns `AuthoredSignalPreservation` with `ProvenNoEffect` on a fresh transition. The target can publish a new program or Native schema and a successor derived Signal topology that retains the installed conditional definitions, including when the successor registers those declarations in a different order. World records the successor graph and runtime images before Native commits and recovers the original mixed publication across owner boundaries. `reclaim_within_budget(..)` can reclaim the exact predecessor overlay after the successor binding commits. | [Directory upgrade and preservation courts](../workspaces/worth-query/crates/worth-query-court-decl-host-integration/tests/worth_query_court_decl_host_integration/host/temporal_conditional_operation/contribution_installation/checkpoint_transition/mod.rs) |
| Watch an installed reading on a named branch | In a Memory or Directory Home, use `session.branches().live_graph(&branch).observe(ObservationPolicy::meaningful_change()).subscribe_reading::<Reading>(&root)`. The watch re-admits the principal on reads and delivery, and emits `BranchClosed` when the branch retires or the Home closes. | [Named branch reading court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/session_reading/live_branch.rs) |
| Compare an authored Signal reading on two named branches | Declare the reading's dependency order with `SignalReadingTopology` and supply its source encoding and node computation through `WorthQuerySignalReadingEvaluator`. In either Home, select the root with `BranchSignalRoot::new(..)` and call `session.branches().compare_derived_to_target(&branch, &target, &root)`. It admits both branches and returns their typed values, recomputations on the branch, and unchanged node artifacts shared with the target. Directory pages can be reused after reopen when their branch head, disclosure scope, schema and program version match. | [Cold Directory parity court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/session_reading/branch_signal_parity.rs) |
| Read or watch an installed Signal reading | Call `session.read::<R>(&root, &parameters)` to read the current branch, reusing scoped Directory pages. Use `subscribe_reading_with_initial::<R>(&root)` when you also need a watch and its authorized starting value. | [Signal reading court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/session_reading/branch_signal_parity.rs) |
| `home.diagnostics()` | Read-only. `schema_catalog()` lists every entity, aspect and field with its uniqueness and merge policy, every relation with its graph laws, deletion policy and merge policy, invariants, managed indexes with their probe types, operation footprints and the authorization topology, each in sorted order. `storage_health()` reports the backing `directory_path`, a Directory Home's media counters, retained storage and live frontier pins. `subscribe_transactions(TransactionTapConfig::bounded(n), on_event)` returns a `TransactionTapGuard` that keeps the newest `n` settled head transitions. Each event carries the operation, branch, exact `resulting_head`, counts, the work this call did and, for a write, its monotonic `duration` from call to commit (none for a branch operation or an adopted preview). Refusals and cancelled gestures emit zero events. A tap opened with `TransactionTapConfig::bounded(n)?.with_refusals()` also keeps each refused action, batch, workflow and writeback in the batch's `refusals` as a `RefusedTransaction`: operation, branch, report code, category, domain refusal code, the refusing invariant's `rule`, `head_before` and `head_after` (`head_unchanged()` shows nothing committed), its place `after_seq` among the events, the work the attempt did and its `duration`. Writes classify refusals only while such a tap is open. `drain_since(seq)` takes the held events. `on_event` runs on the Home's tap notifier thread with no Home lock held. With no tap open, a call pays one atomic load. | [diagnostics court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/branch_merge_dx/diagnostics_court.rs), [transaction tap court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/branch_merge_dx/transaction_tap_court.rs), [bounded tap court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/domain_refusal_dx/transaction_tap_court.rs) |
| `home.storage()` | Inspect retained storage, MVCC counters and Directory `relational_cold_reads()`, run `scrub_step(..)` for a resumable media-integrity pass, `scrub(..)` for explicit integrity targets, or `reclaim_within_budget(..)`, and use `frontier_pins()` to retain history on Memory and Directory Homes. | [Checkpoints and storage](application-home.md#checkpoints), [reclaiming space](application-home.md#release-history-and-reclaim-space) |
| `home.blobs()` | Store objects by namespace and key on Directory and Memory Homes. Stream uploads, condition writes on the current ETag, read ranges, and page by key prefix. | [Named blobs](application-home.md#named-blobs) |
| `session.blobs()` and `BlobField` | Stream a principal-owned upload with `begin_stage(..)` and `finish()`. For bytes available during an action or producer, call `stage_and_write_blob(..)` on the candidate writer or writing view. Use `attach_staged_blob(..)` and `write_blob(..)` for a separately streamed upload. Open an authorized field reader on a session or snapshot with `open_field_read((unique_column, key), blob_column)`. Sweep expired stagings and unreferenced objects with `reclaim_unreferenced(budget)`. | [Large binary blobs](../features.md#large-binary-blobs--chunk-trees) |
| Governed HTTP file routes | Mount `route_multipart_action` for atomic attachment, `mount_resumable_uploads` for durable upload offsets, and `route_blob_download` for authorized conditional and range requests. | [Upload files and serve byte ranges](build-a-web-service.md#upload-files-and-serve-byte-ranges) |
| Inspect a closed Store directory | Run `worth-devtools store inspect`, `verify`, `blobs`, or `recover --dry-run`. | [Store inspection](store-inspection.md) |
| `home.branches()` | Observe installed branches, trace ancestry, fork retained history, and adopt or discard a preview. Use `open_exact_history(..)` from a retained basis and `exact_history_page(..)` to page its history. Archive or close branches through the same handle. Each call is funded by the `&Session` it takes. | [Branches and previews](../workspaces/worth-query/docs/foundations/branches-and-previews.md), [exact history](application-home.md#read-retained-history-with-a-resumable-cursor) |
| `home.inbound()` | Receive signed callbacks in the installed route. The staged entry uses `authenticate(..)`, `correlate()`, `accept()`, then `execute(..)`. Observe terminal custody and use `cleanup_completed(..)` for bounded maintenance. | [Inbound settlement](build-an-application.md#keep-the-original-external-operation-through-settlement-and-cleanup), [Bank callback example](../workspaces/worth-query-bank-world/crates/bank-domain/src/schema/estate/verify_death_notice.rs) |
| Configure Directory Store WAL group commit | Set `HomeConfig::wal_group_commit_policy` or `WorthQueryApplicationHomeRequest::with_wal_group_commit_policy` with `facade::storage::WalGroupCommitPolicy`. Concurrent ordered-journal bundles can share one WAL write and barrier. The defaults cap cohorts at 32 bundles and 4 MiB, with zero leader linger. | [Group commit behavior](../specs/lean/group_commit/README.md) |
| Configure and observe the Directory Store frame cache (W3) | In `worth_store_application::facade`, validate a `StorageBudgetConfig` with `StorageBudgetEnvelope::validate`, then pass it to `ApplicationHomeRequest::with_storage_budget`. Observe `storage().storage_budget()` and `storage().cache_stats()` on the admitted Home. Physical Store integrators can call `ServingPhysicalRuntime::cache_stats()` directly. | [Directory Store cache and budgets](../features.md#directory-store-cache-and-budgets) |
| Append to an ordered journal's tail | Use `OrderedJournal::append_at_tail` with an `OrderedJournalTailAppend` at the Store physical runtime boundary. The cohort leader assigns the next position under the Home journal writer, and the receipt reports it. Use a positioned bundle for compare-and-set publication. | [Group commit behavior](../specs/lean/group_commit/README.md) |
| `home.streams()` | Page the canonical performed-publication journal with `performed_publication_page(&session, ..)`. | [Read APIs](api.md#32-worth-query-host-install-and-run) |
| `home.shared_access()` | Commit and revoke governed collaborator access, and serve authenticated loopback requests from a program-typed Directory Home. | [Shared scope access](application-home.md#shared-scope-access) |

### Session handles

| Handle | Tasks and entry points | Guide |
| --- | --- | --- |
| `session.run_with_key_at_head(intent, &key, expected)` | Require the exact branch head for a fresh caller-keyed mutation. Pass a serving-head snapshot's `head_token()`, the undo cursor's `head`, a commit receipt's `head_token()`, or a decoded `ExpectedHeadToken`. `WorthQuerySessionRunDenial::HeadMoved` leaves the key unused. A committed key replays its original receipt for the same intent on Memory and Directory, including after Directory reopen. | [Caller-keyed head courts](../workspaces/worth-query/crates/worth-query-court-decl-host-single-source/tests/worth_query_court_decl_host_single_source/keyed_expected_head/mod.rs) |
| `ExpectedHeadToken` | From an undo cursor or serving-head snapshot, call `expected_head()` on its head token. Commit receipts provide the expected-head token directly. Gesture settlement receipts carry an exact `head_token()` for undo, redo, or conversion to a keyed-write precondition. Send a Directory token with `to_opaque_string()` and read it with `ExpectedHeadToken::parse_opaque_string(..)` from the host facade, then pass it to either keyed-write API. It remains valid across reopen while the same store and branch occurrence select the same commit at the same reference generation. Invalid wire strings return `ExpectedHeadDecodeError`. Memory tokens are local to their live Home and encoding returns `None`. Each write still requires its own authorization. | [Directory wire courts](../workspaces/worth-query/crates/worth-query-court-decl-host-integration/tests/worth_query_court_decl_host_integration/host/coupled_work_ledger/expected_head/wire.rs) |
| `session.global()` | Read declared global fields on a pinned `snapshot()`. Commit a typed global action with `run(action)`, or require its exact global revision with `run_cas(snapshot.rev(), action)`. Global grants govern access, and sandbox sessions can read but cannot write. | [Global fragments and session access](build-an-application.md#global-fragments-and-session-access) |
| `WorthCrossBranchProjection` + `WorthQueryCrossBranchInvariant` | Reduce a value per key over every branch of a Home and refuse any head move (commit, merge, undo/redo, fork, fast-forward, delete) that would break an invariant on it. Declare the commit rule as an invariant member with `configured:` and register the same projection with `HomeConfig::with_cross_branch_projection` before opening. Directory Homes journal reachability with each move and rebuild on reopen. `keyed_by(field)` ties keys to global records: principals read results with `session.global().cross_branch(&projection, &key)` only while holding the projection's ability on the key's record (else `CrossBranchDisclosureDenied`), deleting a referenced record refuses `StillReferencedByBranches(n)`, and `on_reclaim` reports keys no branch references any more. | [Cross-branch projections and invariants](build-an-application.md#cross-branch-projections-and-invariants) |
| `session.query_approved(..)` | Use an approved emergency elevation for its exact query on the issuing branch. Each admission checks the current principal, supporting grant, and trusted-time window and records the attempt in the Home audit trail. | [Application authorization and emergency elevation](../workspaces/worth-query/docs/capabilities/application-authorization-and-emergency-elevation.md#emergency-elevation-progression) |
| `session.batch()` | Author an atomic edit envelope with `run(key, author)`. Use `.ordered()` for stages that must run in authoring order and `.label(text)?` to name the undo step. After one upfront stage in an ordered batch, `discover_stages_with_output_graph::<Graph, _>(selector)` lets the selector return each late intent and its writer key. Required outputs settle in the same commit. Add `.at_head(expected)` to require an exact branch head for a fresh key. It accepts live head tokens and decoded Directory tokens. A stale head yields `Uncommitted(Denied(..))` with kind `ExpectedHeadMoved` and leaves the key unused. The same committed key and upfront intent recover the original receipt without running discovery, including after recorded workspace gesture adoptions and a Directory reopen. The inner result carries authoring refusals, which discard the draft before submission. The outer result carries host denials. Owned sessions lend this builder through `try_with_session`. Resolve an original retry with `resolve_idempotency(..)`. | [Execute through the program](build-an-application.md#53-execute-through-the-program), [Workspace undo](../workspaces/worth-query/docs/foundations/workspace-undo.md) |
| `session.branches()` | Fork the whole Home with `fork_environment(ForkSpec::sandbox(..))`, `ForkSpec::live(..)` or `ForkSpec::scoped_live(..).admit(Effect::reference())`, reopen a fork with `open_fork(..)` or `open_dry_run(..)`, end leases with `maintain_forks()`, and page active forks in name order with `list_environment_forks(after, limit)`. Each display entry carries the fork identity, parent fork when nested, exact base commit, lease expiry, outbound posture and a scoped fork's `admitted_effects()`. A scoped live fork sends only the effect classes it admits and holds every other with `EffectQuarantinedByForkPolicy`; creating it needs the creator's `ForkAuthorization::scoped_sending(..)` ability for each class in the live Home, and every contact asks for it again, so a revocation there holds later effects. Every transport request names its originating fork with `environment()`. `fork.discard(..)` refuses with `UnsettledBranchEffects`, naming each, while an effect the fork sent awaits its owner's answer. Each page requires the same serving-branch read ability as `list_branches(..)`. A sandbox has `captured_outbound(..)`, its own `clock()` and `into_dry_run(..)`. Cut a named branch with `create_branch(..)`, find one with `branch(..)`, page them with `list_branches(..)`, and end one with `delete_branch(..)`. Bind a Home frontier to an immutable name with `tag_frontier(..)`, and read a branch, tag or disclosed commit with `resolve_ref(..)`. Protect a branch with `set_protection(..)` (`BranchProtection::require_distinct_approver()` is dual control: a reviewed merge lands only when someone who neither proposed it nor resolved, sealed or submitted its review approves it) and advance the serving one with `fast_forward(..)`. A configurable program governs one installation's branches with `WorthQueryHomeConfig::with_branch_authorization(..)` or `WorthQueryApplicationHomeRequest::with_branch_authorization(..)` in place of its `InstallableProgram::branch_authorization()`, and its environment forks with `WorthQueryHomeConfig::with_fork_authorization(..)` or `WorthQueryApplicationHomeRequest::with_fork_authorization(..)` in place of its `InstallableProgram::fork_authorization()`, bound to the tenant or site that Home serves. Read what changed between two references with `diff(..)`, see what a merge would do with `preview_merge(..)` (or `preview_merge_with_target_changes(..)`, whose `target_changes()` compares the target against the real or recursively synthesized base when an exact diff is available), and merge one branch into another, with its workflows and as it was reviewed, by `merge(..)`. `merge_bases(..)` returns every maximal common ancestor of two references, including all real ancestors in a criss-cross. Merge proposals and previews synthesize the virtual comparison base. Take one commit's change onto a branch with `cherry_pick(..)`, and undo one with `revert_commit(..)`. Show a principal part of the product with `diff_within(..)` and `preview_merge_within(..)`; a program's `BranchAuthorization::reaching(..)` withholds the records it does not reach and lets it merge, approve or promote where it reaches every touched record. `authorization_impact()` on a preview, merge outcome or review packet lists the changes that move installed authority rules, and an approval whose grant the other side revoked conflicts as `RebacGrantStale`. Propose a merge for someone else to approve with `propose_merge(..)`: its typed value, relation, lifecycle and naming conflicts are resolved in a durable `MergeSession` (`next_unresolved`, `resolve_field`, `resolve_relation`, `resolve_lifecycle`, `resolve_naming`, `seal_and_submit`), resumed by id with `resume_review(..)`, shown as a content-addressed `review_packet(..)`, and settled once by `approve_merge(..)` with that packet's digest. Call `materialize_review(..)` to inspect settled outputs through ordinary reads on its candidate branch. Fetch the packet after materializing to bind approval to the exact candidate head. Promote a fork's changes with `allocate_promotion_key(..)` then `promote_from_fork(..)`, learn a lost promotion's fate without the fork from `recover_promotion(..)`, and withdraw an unused key with `cancel_promotion(..)`. A merge, approval, promotion, pick or revert sets aside output that fresh-evaluating producers derived and derives again the outputs `merge_recomputation()` declares; `recomputed_outputs()` lists them, `recompute_outputs(branch)` finishes an interrupted one, and `preview_merge_impact(..)` names the declared queries and outputs a merge can change. Pass a scope for `preview_merge_within(..)` disclosure, or `None` with branch-read authority for full-product impact including persistent names and workflows. Read what made a commit with `commit_provenance(..)`, where a merge stands with `merge_occurrence(..)`, and reapply an undone merge with `reapply_undone_merge(..)`. Ask which branch abilities the principal holds with `capabilities()`; a principal with none gets an all-`false` answer, not a refusal. Read the principal-attributed branch `audit_log(after, limit)` and watch catalog changes with `watch_catalog()`. Every `BranchDenial` and `MergeDenial` has a `user_summary()` with its own `code()`; `BranchDenial` stays at most 128 bytes and `merge_denial()` reaches the merge refusal behind a fast-forward; a conflict's `kind().code()` and `subject().code()` are stable wire codes. Previews, diffs, conflicts and `BranchEntry` implement `serde::Serialize` for display and never deserialize. | [Environment forks](../workspaces/worth-query/docs/foundations/environment-forks.md), [named branches and tags](../workspaces/worth-query/docs/foundations/branches-and-previews.md#named-branches-tags-and-protection), [diff and merge](../workspaces/worth-query/docs/foundations/branches-and-previews.md#diff-and-merge), [workflows in a merge](../workspaces/worth-query/docs/foundations/branches-and-previews.md#workflows-in-a-merge), [picks and reverts](../workspaces/worth-query/docs/foundations/branches-and-previews.md#pick-and-revert-one-commit), [scoped disclosure](../workspaces/worth-query/docs/foundations/branches-and-previews.md#show-part-of-a-diff-or-preview) |
| `session.undo()` | Personal Ctrl+Z and Ctrl+Y on the session's branch, with no commit written. `cursor()` reads the posture and the `UndoHeadToken` that `undo(head)` and `redo(head)` compare and swap on; a stale token refuses with `HeadMoved`. `with_step_label(..)` labels the next new commit from `run(..)`, `run_with_key(..)`, `workflows()` (birth, conventional operation, or capability operation), or `batch()` (edit envelope), and `begin_group(..)` opens a modal group whose `adopt()` is one undo step. `watch()` polls cursor changes. Protected and shared branches refuse with `SharedBranchRequiresRevert`; steps over external effects, unsettled aftermath, open obligations or an open group refuse with `RewindBlocked(..)`. Every move and refusal is audited. `owned_session.undo()` is the same on an owned session. With branch-read disclosure, `snapshot.head_token()` on a borrowed or owned snapshot pairs an exact head token with its pinned reads. Use `snapshot_at_head(outcome.current_head, read)` on either session, or `pin_snapshot_at_head` to hold the basis to pair the returned undo or redo cursor with those reads. A different pinned head refuses with `HeadMoved`, including after returning to the same commit at a new reference generation. | [Workspace undo](../workspaces/worth-query/docs/foundations/workspace-undo.md) |
| `session.workspace()` | Use `begin_gesture(..)` to edit on an isolated fork of the serving branch or a live personal named branch selected with `session.on_branch(branch)`. Use `unsettled_gestures()` to list unsettled forks. Use `gesture.run_refreshing::<Family, _>(edited, edit)` to refresh downstream features before adoption. Cancel a borrowed gesture or pass its completed preview to `home.branches().adopt_preview(..)`. Use `owned.begin_gesture(..)` for a gesture that can outlive the call. Beginning requires branch read and create abilities plus the fork ability. Owned adoption also requires branch merge and delete abilities, a live principal, and the exact personal parent head. On a named branch, adoption advances the existing reference, retires the gesture fork, and records one undo step that survives Directory reopen. Cancel explicitly to retire an abandoned gesture while the Home is open. Use `owned_gesture.subscribe_preview(query)` for a live view of the fork. It detaches when the gesture adopts, cancels or drops, and then refuses with `PreviewClosed`. | [History gestures](history-gesture-groups.md), [retained preview custody](build-an-application.md#56-retain-preview-custody-across-refusal), [downstream refresh](build-an-application.md#refresh-the-features-downstream-of-an-edit) |
| `OwnedWorkspaceGesture` | Within `gesture.with_session(..)`, run `session.batch()` with an output graph, then use `session.query(..)` to read settled output projections on the private branch. Repeat for each preview. A keyed retry can recover a receipt inherited at the fork base, including from recorded workspace adoptions. Read that receipt’s output with `snapshot_at_original_receipt(..)`. Cancel to discard the fork, or use `adopt_and_pin()` to publish a changed gesture as one labeled undo step and request an exact read pin. For an unchanged fork, it retires the fork and returns `Unchanged` with the parent head receipt, an optional read pin, and a continuation if component cleanup is pending. `AdoptedWithPin` carries a receipt and an owned snapshot supporting `query(..)` and `read(..)`. Both `adopt()` and `adopt_and_pin()` return a receipt whose `head_token()` can drive the next keyed write or undo. A returned snapshot pins that same exact head. `CommittedWithoutPin` carries the adoption receipt so a caller can request that head with `pin_snapshot_at_head(receipt.head_token())`. A moved parent returns the gesture with `ParentBranchAdvanced`. | [Coupled gesture courts](../workspaces/worth-query/crates/worth-query-court-decl-host-integration/tests/worth_query_court_decl_host_integration/host/coupled_work_ledger/gesture.rs) |
| `session.into_owned()` | Keep a desktop session alongside its Home and lend the full Session API with `with_session(..)` for workspace, preview, subscription and governed preview comparison calls. Its `principal()` and `current_principal()` lend the proof it was created with and the one it acts under. | [Application Home](application-home.md) |
| `session.graph()` | Follow a disclosed self-relation with `walk(..)`, `closure(..)` or `reaches(..)`. Use the admitted walk's bound and disclosure contract. | [Invariant walks](../workspaces/worth-query/docs/foundations/invariant-walks.md) |
| `query_definition.disclose_rows_by(ability)` | Apply an installed entity ability to one-shot direct reads, stored root paths and native managed-index Parents. Stored paths check endpoints of the disclosed kind before traversal. Managed-index readiness retains provider material for the admitted audience, including ranking inputs. A pin checks row authority at the pin and at current head. `query_result(..)` supplies a row-scoped receipt with result and projection counts. | [Per-row query disclosure](../features.md#per-row-query-disclosure) |
| `session.snapshot_at_recorded_commit(commit, work)` | Pin an earlier retained commit on the session's branch. Pass a commit identity from `merge_bases(..)` on either Home medium or a durable Directory commit coordinate across reopen. | [Causal audit reads](../workspaces/worth-query/docs/capabilities/causal-audit-reads.md) |
| `snapshot.query(..)` for a native managed index | Opt the Source and Parent into pinned snapshots. A row-disclosed Parent checks its row ability at the pin and at current head before reading the admitted occurrences. Other Parents check their Source READ at both bases. Direct Source reads require the Source's own READ ability. | [Pinned snapshot reads](../features.md#parallel-reads-on-a-pinned-snapshot), [Source authorization court](../workspaces/worth-query/crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/application_invariant_acceptance/managed_index/maintained/source_authorization/court/reads.rs) |
| `session.ensure_managed_index_ready::<Intent>(scope_key)` | Prepare the index selected by a declared Parent query before pinning. Pass the declared scope key, or `None` for a principal-scoped query. Readiness returns a handle with redacted `Debug` output. Use `snapshot.query_indexed(..)` to read a pinned native index and `WorthQuerySessionReadBasis` for generic queries and readings over either basis. In a managed Source provider, `row.with_optional_content(..)` lends a present field's canonical bytes and returns `None` for an absent value. | [Pinned snapshot reads](../features.md#parallel-reads-on-a-pinned-snapshot) |
| Branch isolation | Use `session.branches().set_protection(..)` with `forbid_merge_as_source()`, `forbid_merge_into()` or `forbid_branch_from()` to refuse merge and cherry-pick sources, merge targets and branch or environment fork origins independently. | [Named branches and protection](../workspaces/worth-query/docs/foundations/branches-and-previews.md#named-branches-tags-and-protection) |
| `session.live()` | Subscribe for effect deltas or whole-result updates, and watch an ordered managed index. Use `observe(policy)` to choose which commits a whole-result view delivers: the default `ObservationPolicy::meaningful_change()` cuts off commits that change nothing the query reads. `observe(..).subscribe_clock::<Binding>()` with `refresh_with_clock(..)` delivers a commit before the timer that fired it. A clock watch returns `BranchClosed` through `check_open()` after its named branch retires or its Home closes. Use `watch_governed(..)` for freshly admitted disclosure on refresh. | [Ordinary application front door](../workspaces/worth-query/docs/foundations/ordinary-application-front-door.md), [provider indexes](build-an-application.md#construct-committed-provider-indexes) |
| `session.observed()` | Install a `WorthObservedChannel` with `setup.observed_channel::<C>()`. Publish `ObservedPublication { key, value }` under the declared scope ability, or inspect through `reader().read::<C>(key)`. Use `watch::<C>(key)` for observation notifications and `next_wake::<C>(key)` for the current freshness deadline. Memory and Directory Homes retain one process-local value per key. Installed live readings can declare an observed input on their authorized root. | [Observed channels](observed-channels.md) |
| `session.workflows()` | Use `with_request(..)` for the installed workflow's publish, discover, start, advance, proposal, approval and observation operations. Enroll a workflow birth with `enroll_birth::<Spec, Role, _>(definition, intent, &key)`, or `owned.enroll_workflow_birth(..)`: the Session prepares, binds and funds the creator and returns its commit with the enrolled instance. Run the exact operation a workflow awaits with `execute_capability_operation::<Spec, _>(&required, intent, &key)` or `execute_operation::<Spec, _>(..)` for conventional admission. The Session checks the installed transition and applicable actor rule, then funds the commit with its own lease. For a declared source-only action, bind the operation description with `for_workflow_operation(..)` and select its owner with `session.workflows().retain_operation::<_, Action>(binding)`. Owned sessions can lend the same API through `try_with_session(..)`. | [Author and run workflows](build-an-application.md#6-author-publish-and-run-workflows), [workflow contracts](../workspaces/worth-query/docs/foundations/workflows.md) |
| Authored workflow birth principal links | Use `link_from_principal::<Binding, _>(..)` for an acting principal → created entity relation, or `link_to_principal::<Binding, _>(..)` for the reverse. Declare Link access for the exact relation and read access to the bound principal and its identity field. The birth commits the link with the entity and workflow enrollment. | [Workflow contracts](../workspaces/worth-query/docs/foundations/workflows.md) |
| `session.resources()` | Use `with_request(..)` for installed managed resources and `close_occurrence(..)` for one retained occurrence. A pending occurrence follows its installed cancellation policy. | [Application resources](../workspaces/worth-query/docs/capabilities/application-resources.md), [resource policies](build-an-application.md#ordinary-query-resource-policies) |
| `session.schedule()` | Ask the installed temporal node for its `next_wake(..)`. The Home operator obtains the exact installed handle with `home.desktop_clock::<Binding>()`. On reopen or a foreground tick, hand that authority to `catch_up_until::<Binding>(&clock_authority, now, policy)` to advance due occurrences on the Session's branch under its execution policy. Declare a recurring rule with `#[derive(WorthQueryRecurringRule)]` and seed it with `Rule::seed_hub` and `Rule::seed_rule`. Optional `schedule(Binding => Handler)` generates a handler for creating, rescheduling and cancelling rules through `session.run(..)`. Optional `on_fire` and `access(..)` declarations commit domain effects atomically with schedule advancement. The fire operation uses the standard operation access clauses and accepts reusable access fragments. If a `prepare_fire` or `on_fire` callback refuses with a `WorthQueryDomainRefusal`, the catch-up report preserves its code and message. | [Desktop temporal contributions](build-an-application.md#desktop-temporal-contribution-and-reopen-catch-up) |
| `session.index::<I>()`, `snapshot.index::<I>()` | Fold a natively maintained index that declares its `summary`: `root_summary(parent)` for the whole scope and `range_summary(parent, keys)` between two keys of its order. A Parent query of `I` supplies the scope and read authority. Use the same folds through `owned.try_with_session(|session| session.index::<I>().root_summary(parent))` and pinned `snapshot.index::<I>()` (reading the snapshot's immutable committed basis while authorizing at branch head); calls after Home retirement return `HomeClosed`. | [spatial_index_dx fold court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/spatial_index_dx/fold_court.rs) |
| `owned.snapshot(\|snapshot\| …)` | Pin one committed basis for several typed queries (including managed-index queries and `snapshot.index::<I>()` summary folds) inside the callback. The pin releases on return, and calls after Home retirement return `HomeClosed`. | [owned snapshot court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/exclusive_case_dx/owned_snapshot_court.rs) |
| `session.compute()` | Assess an action with `dry_run(..)` or admit a managed `demand(..)`. Keep a resumable demand with `into_continuation()` and advance it through `advance_demand(..)` on a fresh request. Run a `ManagedComputeJob` in bounded steps with `start_managed(job)`: `handle.advance(&mut budget)` yields progress or completes, holds no snapshot or Home lock, and stops when its Session is cancelled. | [Managed computation](build-an-application.md#36-declare-and-install-a-partitioned-managed-computation) |
| `session.authority()` | Use `with_command(..)` to fund a command from the Session's principal model. Use `admit_read_access(..)` for a scoped read capability. Use `eligibility(..)` and `eligible_among(..)` for single-scope checks, `eligible_scopes(..)` for single-pass batch scope checks (`check_many`), and `accessible_scopes(..)` for branch-pruned keyset-paginated list scoping (`lookup_resources`) over the distinct keys of the scopes the principal reaches. Both calls share a governed key index. They are also available on `session` and `session.pin_snapshot()`. | [Principal admission](build-an-application.md#51-who-is-asking-principal-and-request-scope), [authorization and elevation](../workspaces/worth-query/docs/capabilities/application-authorization-and-emergency-elevation.md) |
| `session.audit()` | Ask `why_observed(..)`, `why_changed(..)`, `evaluated_by(..)` or `explain_reuse(..)` through fresh observation and audit authority. | [Causal audit reads](../workspaces/worth-query/docs/capabilities/causal-audit-reads.md), [record and aspect history](../workspaces/worth-query/docs/capabilities/record-and-aspect-history.md) |
| `session.inspect()`, `snapshot.inspect()` | Browse records without the application's Rust types. `entities(entity, after, limit)` returns a `DynamicEntityPage` of rows in key order, with an opaque `next_cursor` bound to its entity. `neighborhood(entity, key, limit)` returns one hop of outgoing and incoming edges. Fields and relation payloads are keyed by `(aspect, field)` as `home.diagnostics().schema_catalog()` names them. Values are `DynamicFieldValue`s; an `EntityRef` shows a key or `None`, never an identity. A `snapshot.inspect()` reads the commit its snapshot pins. Inspection follows the program's `BranchAuthorization`: `reading` shows the whole product, with keyless records under an opaque `#` handle and relation payloads. Otherwise `disclosing` shows only disclosed columns of a kind a `reaching` key covers, only records the principal reaches, and only edges between two such records, without payload. A hidden record answers `Unavailable` exactly as a missing one does, and pages and cursors do not depend on hidden records. A program without `BranchAuthorization` answers `DisclosureDenied`. | [paging court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/governed_inspect_dx/paging_court.rs), [disclosure court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/governed_inspect_dx/disclosure_court.rs), [neighborhood court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/governed_inspect_dx/neighborhood_court.rs), [pinned basis court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/governed_inspect_dx/pinned_basis_court.rs) |
| `session.recovery()` | Inspect or advance retained recovery, or request `resolve(..)`, `safe_retry(..)`, `compensate(..)` or `reconcile(..)` as allowed by the original effect. | [Recover an action sub-step](build-an-application.md#recover-an-action-sub-step), [external settlement](build-an-application.md#keep-the-original-external-operation-through-settlement-and-cleanup) |

### Derived answers and work counts

| Task | Entry point | Guide |
| --- | --- | --- |
| Read one pinned revision concurrently | Share `Home<P>` and call `session.pin_snapshot()` once. Lend the snapshot to scoped threads for queries or derived readings. `owned.pin_snapshot()` holds the Home's close loan and supports derived readings across threads until drop. Every request still admits the principal and grants. | [Parallel snapshot courts](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/session_reading/parallel_snapshot.rs) |
| Read the revision just committed on a Memory or Directory Home | Call `session.run_and_pin(action)` to get the commit and its pinned snapshot. `snapshot.selected_commit()` matches `commit.revision()` after the branch advances. On Directory Homes the frontier pin shares the mutation’s WAL member and survives recovery. | [Mutation snapshot courts](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/session_reading/performed_snapshot.rs) |
| Read a derived answer | Use `session.read::<R>(&root, &parameters)` or the same on an owned Session. Compose readings at one commit with `session.snapshot(\|snapshot\| …)` or `owned.snapshot(\|snapshot\| …)` and `snapshot.read::<R>(..)`. Each reading admits the principal at the branch head. Its read loan ends before computation. A memoized `summarize_exclusive_incoming` tracks the selected parent’s sum and source census. | [Read a derived answer](build-an-application.md#read-a-derived-answer), [session_reading courts](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/session_reading/courts.rs) |
| Count the work a call caused | Use `session.with_work_ledger()` with `run(..)`, `read(..)` or `record(..)`. Ask `OperationWorkLedger` for evaluation counts by marker. Use `read_work()` for graph probes, scan candidates, edges, index entries and their total across a commit, reading or query. Open the pin inside `record(..)` to count pinned calls. | [Count the work](build-an-application.md#count-the-work-a-call-causes), [owned graph read-work courts](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/cost/owned_graph_reads.rs), [feature refresh ledger courts](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/feature_refresh/ledger_courts.rs) |

Two focused Session helpers also operate on admitted reads. Use
`session.naming().read(intent)` for an authored persistent-name projection
and `session.collection().summary(..)`, `derived(..)` or `rollup(..)` to
shape an admitted query within the same execution budget. See the
[query and output guide](build-an-application.md#10-where-to-go-deeper).

## Declarations and packages

| Task | Entry point | Guide |
| --- | --- | --- |
| Start a single-feature embedded Home | Use `worth_query_home_program!` to declare its schema and program together, then `HomeConfig::desktop_default(build)` with explicit principal bootstrap. Set the contribution members and commit rules in the declaration. | [Embedded notebook court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/embedded_home/mod.rs) |
| Author fallible action bodies and scope deletion | Pass `finish_pure_definition()` directly to `body_action`. Use `typed_body().delete(Entity::reference())` with declared read and delete access. Normal authorization, ownership and commit rules govern the deletion. | [Embedded notebook court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/embedded_home/mod.rs) |
| Declare schema and domain values | Use `WorthQuerySchema`, `WorthQueryRecord`, `WorthQueryRelation` and the typed value derives. `WorthQueryVocabulary` also implements `KnownProjectedHeapBytes` (zero). A `WorthQueryAction`'s `access(writes: [Row::COL.field])` also declares that column's `OperationWrites<Op>`. | [Application authoring](build-an-application.md), [declaration API](api.md#31-worth-query-decl-declare-meaning) |
| Seed a fresh Home in one commit | Supply `WorthQueryHomeConfig::with_initial_state_rows` and populate `with_initial_state`. The row count funds the opening request while the Home installs its ordinary execution policy. | [Home opening](build-an-application.md#41-one-program), [initial Source construction](build-an-application.md#maintain-a-provider-source-for-an-invariant) |
| Declare, seed, replace and project an exclusive case | Use `WorthQueryOneOf` with `fragment`, `entity`, and optional `cases_mod`. Seed it, field-less cases included, with `WorthQueryApplicationEntitySeed::one_of`. Replace the case atomically with `View::write_one_of`. Use `write_one_of_delta` with the observed prior and desired next value to skip equal values or retract an optional case. Project the whole group with `#[worth_query(one_of = Group)]` on the enum (or `Option<Enum>` for an optional group), or an opt-in case subset with `#[worth_query(one_of = Group, cases(CaseA, CaseB))]` on `Option<Enum>` (unselected cases project as `None`). | [Derive declarations](build-an-application.md#derive-declarations), [exclusive_case_dx court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/exclusive_case_dx/mod.rs) |
| Read a producer's inputs through a fragment view | Open `WorthQueryProducerInputReader::fragment(F)` in `capture_inputs`, or `BeforeDecisionReader::fragment(F)` on a predecessor or original observation, entering with `for_fragment()`. Both read records, `WorthQueryOneOf` cases, content, owned children and relations, and issue no writable target. A capture whose refused read is discarded publishes nothing. | [Captured inputs](build-an-application.md#capture-producer-inputs-before-preparing-required-parents), [producer_fragment_dx court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/producer_fragment_dx/mod.rs) |
| Share fragment code across operation or capture bindings | Call `erased_fragment_reader()` on a decision or producer input reader, or `erased_fragment_writer()` on a candidate. Pass the schema-only loan to a helper and open its `fragment(F)`. Reads and mutations use the original admission, including capture refusal retention. | [erased fragment court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/exclusive_case_dx/style_delta_court.rs) |
| Read a fragment beside derived relations in one projection | Open `WorthQueryApplicationInvariantProjectionReader::fragment(F)` inside `WorthQueryApplicationInvariantProjectionAuthority::project`, entering with `for_fragment()` or `View::resolve`. The view reads records, `WorthQueryOneOf` cases, content, owned children and relations at the snapshot, and under the work, of that reader's `entity_member`, `derived_member_relations_from`, `graph_component_of` and `component_lineage`. It issues no writable target. | [exclusive_case_dx projection court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/exclusive_case_dx/projection_court.rs) |
| Resolve a held persistent name from a projection, an observation or a producer's input capture | Call `WorthQueryApplicationInvariantProjectionReader::resolve(&held, &selection)` inside `project`, `BeforeDecisionReader::resolve(&held, &selection)` on a predecessor or original observation, or `WorthQueryProducerInputReader::resolve` / `resolve_in` in `capture_inputs`. Each resolves at that reader's own snapshot under its work budget. The observation requires the kind as a declared read, and answers `BeforeEntity` handles no current read or write accepts. The capture's answer is a tracked input: splitting, retiring or re-owning a resolved record reruns the capture. | [Holding and resolving names](build-an-application.md#holding-and-resolving-names), [projection court](../workspaces/worth-query/crates/worth-query-court-decl-host-persistent-naming/tests/worth_query_court_decl_host_persistent_naming/persistent_naming/projection_reads.rs), [observation court](../workspaces/worth-query/crates/worth-query-court-decl-host-persistent-naming/tests/worth_query_court_decl_host_persistent_naming/persistent_naming/coupled/producer/before_courts.rs), [capture court](../workspaces/worth-query/crates/worth-query-court-decl-host-persistent-naming/tests/worth_query_court_decl_host_persistent_naming/persistent_naming/coupled/producer/anchored/courts.rs) |
| Observe and remove fragment members | Observe an entity with `View<Reading>::observe`. Use `View<Writing>::delete`, `unlink`, and `remove_aspect` under the operation's installed access. | [Operation access](build-an-application.md#21-declare-operation-access-once), [exclusive_case_dx court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/exclusive_case_dx/note_court.rs) |
| Declare whole-record and one-of access | Use `reads_records`, `writes_records`, and `removes` with aspect markers, and `reads_one_of`, `writes_one_of`, and `removes_one_of` with group markers. | [Operation access](build-an-application.md#21-declare-operation-access-once), [exclusive_case_dx court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/exclusive_case_dx/mod.rs), [coupled_feature_dx access declarations](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/coupled_feature_dx/cut.rs) |
| Declare feature and producer readiness | Set `locality_and_change`, `readiness`, and `required_pair` on `WorthQueryFeature` to wire `WorthQueryFeatureReadiness` and `WorthQueryProducerReadiness`. Use `ownership` and `predecessor_reads` on `WorthQueryProducer`. | [Derive declarations](build-an-application.md#derive-declarations), [coupled_feature_dx court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/coupled_feature_dx/mod.rs) |
| Retire a native source and its producer publications | Opt the producer into `SourceScopeCascade`. Retire the authored source and the complete owned publication roster in one action with typed `retire_output` roles. The action can use ordinary forward execution without a recorded correction. | [Source-owned producer publications](build-an-application.md#source-owned-producer-publications), [retirement court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/producer_fragment_dx/retirement_court.rs) |
| Refresh coupled outputs through a derived prerequisite | Declare an occurrence prerequisite query with `root_path(derived(Rel))` and `type Selection = ()` to select all projected roots. Query retains the full selection and the coupled wave orders the resulting occurrences. | [Repeated-family required outputs](build-an-application.md#repeated-family-required-outputs) |
| Follow a fallible derived relation | Use `WorthQueryDerivedRelation` with `from_projected` or `to_projected` and a recipe returning `Result`. Follow it in a query with `root_path(derived(Rel))`. | [Derive declarations](build-an-application.md#derive-declarations), [coupled_feature_dx court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/coupled_feature_dx/mod.rs) |
| Index boxes beside unbounded rows | Use `WorthQuerySpatialBox3D` as a `WorthQueryOrderedIndexDomain` summary. A row with no finite box is `universal()`: every probe reaches it and its finite siblings stay prunable. | [spatial_index_dx broadphase court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/spatial_index_dx/broadphase_court.rs) |
| Build a multi-key (1→N posting-list) index with BM25 top-k | Implement `WorthQueryMultikeyIndexDomain` and install `WorthQueryMultikeyIndexAdapter` (re-exported from `worth_query_host::facade::ordered_index`) for exact, AND, OR, ordered key-range, and deterministic quantized integer BM25 `TopK` probes with branch-and-bound block pruning and authorized-only corpus statistics. Directory checkpoints retain stamped posting pages. The first authorized read can restore a flat inline Source directly from the checkpoint. Invalid posting material is rebuilt from the authoritative Source when that Source is available. | [multikey_postings engine](../crates/worth-relational-indexes/src/multikey_postings.rs) |
| Refine a stock index, or supply its provider at runtime | Set `refinement = Some(row_fn)` on a stock `kind` and read through a `managed_index_refined` query. Declare `managed_index field(Index, Provider) { install: .. };` to take a provider value from the Home configuration. | [spatial_index_dx schema](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/spatial_index_dx/schema.rs), [program](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/spatial_index_dx/program.rs) |
| Discover nearby rows inside a commit invariant | Ordinary invariants declare `managed_index_read(..)` and retain each observed scope entity with `planner.retain_managed_index_at(&binding, &scope)`. Use `managed_index_source(..)` and `planner.retain_managed_index(&binding)` for rules dispatched per affected Source scope. Both can call `query_entities(&entity, &probe)` on committed and proposed index views in preparation and evaluation. Each hit carries a typed source entity and its projection. | [Invariant managed index reads](../workspaces/worth-query/docs/foundations/invariants-and-read-observations.md#discover-entities-with-a-managed-index) |
| Discover nearby entities inside an operation decision | Declare `operation_managed_index_read::<Binding, _, _>(operation)` and call `DecisionReader::index_query_entities::<Binding>(intent)`. Each hit carries a typed entity and its projection in canonical entity-key order. Coupled decisions see the applied candidate and retain empty selections. | [Decision reads and producer index bases](../features.md#decision-reads-and-producer-index-bases) |
| Read a managed index from a producer | Declare the operation's Parent read and the producer's matching basis. Use `authored_source_managed_index_reads(...)` for reads over authored Sources, including fresh evaluation, `prior_committed_output_index_reads(...)` for an ordinary producer's prior committed output, and `settled_parent_basis_index_reads(...)` for the committed output of the target parent in a two-parent causal merge. For coupled authored changes, `DecisionReader::observed_source_delta::<Binding>(intent)` returns the changed Source entities on both sides of an admitted maintained index. Home opening validates the declared dependencies. A commutation producer must settle to the same result as evaluating the merged authored inputs. | [Decision reads and producer index bases](../features.md#decision-reads-and-producer-index-bases) |
| Fold an index in a decision or invariant | Declare `summary = Type` and, for key ranges, `WorthQueryManagedIndexRangeFold`. Use `DecisionReader::index_root_summary::<I, _>(..)` and `index_range_summary::<I, _>(..)` under `operation_managed_index_read`, or `root_summary` and `range_summary` on an invariant's `committed()` and `proposed()` reads. A commit-boundary rule reads the signed sum an operation reads with `summarize_exclusive_incoming` by resolving `resolver.typed_incoming_sum(relation, field)` and calling `view.summarize_exclusive_incoming(&sum, &target)`. Preparation applies changed incoming contributions to the selected indexed total, and evaluation consumes that prepared value. A merge that breaks the rule conflicts as `PostMergeInvariant`. | [spatial_index_dx survey](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/spatial_index_dx/survey.rs) |
| Diagnose an installed-schema refusal | Match `WorthQueryInstalledApplicationSchemaDenial::kind()` and read `query_denial()` or `operation_denial()` for the exact member refusal. An operation's `aftermath_denial()` carries the aftermath kind and subject, including correction-binding validation reasons. The denial types and kinds are available from `worth_query_host::facade`. | [Host facade](../workspaces/worth-query/crates/worth-query-host/src/facade.rs) |
| Install a principal-only standalone operation | Use the public `operation_requires_principal` builder method when installing a principal-only operation outside a program. | [Derive declarations](build-an-application.md#derive-declarations), [coupled_feature_dx court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/coupled_feature_dx/standalone_operation.rs) |
| Own keyed children and cascade their deletion | Declare `owned(key = .., cascade_delete = ..)` on a `WorthQueryRelation`. Read children with `owned_child_by_key(..)` or `owned_children(..)` on `DecisionReader` or on a fragment's `View<Reading>`, whose child `view.target(&child)` makes writable. Installation refuses an operation that deletes an owner without its whole cascade's authority (`cascade_authority()`). Observe key collisions and restricted deletions with `WorthQuerySessionRunDenial::owned_relation()`. | [Own keyed children](../workspaces/worth-query/docs/modeling/relation-laws.md#own-keyed-children), [compiled courts](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/owned_children_dx/schema.rs), [fragment view court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/owned_view_dx/mod.rs) |
| Declare actions, read closure and rules | Use `WorthQueryAction`, typed selectors and the declared operation reads and writes. Use `worth_query_actions!` to share action coordinates and `workflow_requirements = ..` to require a workflow's authority. A hand-written `worth_query_mutation_binding!` takes the same record column scope as `scope Row::COL.field, value read,` or `scope Row::COL.field, principal,`. Author invariants with their read observation and scope. | [Mutations](build-an-application.md#52-mutations-intent-binding-handler), [invariants and read observations](../workspaces/worth-query/docs/foundations/invariants-and-read-observations.md) |
| Judge trusted time and commit origin in a commit rule | Read `context.admitted_at()` and `context.commit_origin()` on `WorthQueryApplicationInvariantContext`. Actions and branch settlements (merge, cherry-pick, revert, archived-commit replay) see one reading of the target's trusted time; `commit_origin()` is `Authored` or `BranchSettlement`, so step rules judge only authored commits. A Home whose time source cannot be read refuses `SourceUnavailable`. | [Trusted admission time](build-an-application.md#trusted-admission-time-in-handlers-and-commit-invariants), [settlement court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/admission_time_dx/settlement_court.rs) |
| Onboard and revoke principals across a Home | Add the `worth_query_principal_registry!` fragment to `global_fragments` and submit the generated actions through `session.global()`. Branch resource grants can refer to those principals by key. Directory Homes with branch-scoped accounts can opt into the explicit registry transition. | [Onboard principals at runtime](build-an-application.md#onboard-principals-at-runtime), [registry courts](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/rebac_eligibility_dx/registry_court.rs) |
| Declare queries, ordered indexes and live reads | Use `WorthQuery`, `WorthQueryRow` and `WorthManagedIndex`. Set `ability = Ability::reference()` (also spelled `authorization`) or opt in with `public = true`. Use `live = whole_result` to subscribe to the full result. | [Declared query closure](../workspaces/worth-query/docs/foundations/declared-query-closure.md), [compiled query declarations](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/unified_hard_dx/queries.rs) |
| Author a program feature with readings and Home policy | Declare `reading(Reading) { value: expr; };` in a feature to register the reading and its operation. Use `reading_ref` for a shared operation that is already declared. In `worth_query_home_program!`, add `installable: { ... }` to implement Home hooks such as `branch_authorization`. | [Embedded Home court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/embedded_home/mod.rs) |
| Write a relation payload column from an action | Add `SelectionType => selection()` to `access(writes: [...])` on `WorthQueryAction`. The derive supplies the write capability for the selection type and registers its specified relation field. Declare the relation in `read_relations`. | [Branch merge court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/branch_merge_dx/schema.rs) |
| Initialize or update a record from an action | Use `init_records: [Row]` for scalar initialization and `write_records: [Row]` for writable scalar columns. Pass `Row::WRITABLE_COLS` selections to `CandidateWriter::upsert_field` or `upsert_optional_field` after selecting a created or observed target. | [Initialize and update record columns](build-an-application.md#initialize-and-update-record-columns) |
| Declare a variable-length binary column | Derive `WorthBinaryValue`, declare `max_bytes`, and register the value with `worth_query_binary_bindings!(Codecs; Value)`. | [Binary binding rustdoc](../workspaces/worth-query/crates/worth-query-declaration/src/value_binding_macro.rs) |
| Derive identities for application roles | Pass `custom Role::Name.segment()` to `worth_query_identity!` with a const expression returning one segment. The namespace preserves built-in roles, explicit overrides and slot names. | [Identity macro rustdoc](../workspaces/worth-query/crates/worth-query-declaration/src/application_identity_macro.rs) |
| Show an output demand refusal | Use `WorthQueryUserFacingRefusal::user_summary()` on `WorthQueryOutputDemandDenial` or `WorthQueryApplicationOutputDemandDenial`. The user-safe message and category accompany the original redacted operator report, including its code and retry hint. | [Refusal summary court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/unified_hard_dx/refusal_summary_court.rs) |
| Declare a derived reading and keep its answers | Derive `WorthQueryReading` with `root`, `context` and `reads(..)`, or name an existing read operation with `operation = ..`. Inside `reads(..)`, declare abilities with `authorize(..)`, a related authorization scope with `scope_path(..)`, and payload columns with `content_fields(..)` or `relation_fields(..)`. Derive `MemoFootprint` on the answer and add `memoize(capacity = N, bytes = B)` to retain it. Governed memos require `disclosure_scope_key = principal`. Install with a feature's `reading(..)` member or `setup.reading(..)`. | [Read a derived answer](build-an-application.md#read-a-derived-answer), [governed content court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/content_case_dx/reading_court.rs), [relation reading court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/branch_merge_dx/relation_reading_court.rs) |
| Recurse deeply in an authorization rule | Declare `recursive(index = "name", max_depth = .., max_pairs = ..)` on the self `WorthQueryRelation` (or `ApplicationRelationIntegrity::recursive(..)`). Each commit that writes the relation keeps its reachability closure; a graph past the declared depth or pairs still commits and its checks walk the relation live until it fits again (`authorization_index_fallbacks()`, `home.diagnostics().reachability_closures()`). Transitive steps over it read the closure; one deeper than 8 hops over a relation without a closure is refused at declaration (`RecursiveAuthorizationRelationRequiresIndex`). `schema_catalog()` shows each path's compiled plan (`AbilityPolicyDescriptor::step_plans`) and the closure ceiling; `OperationWorkLedger::authorization_index_entries_read()` counts closure lookups. | [closure court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/rebac_transitive_dx/closure_court.rs), [Relational closure courts](../crates/worth-court-relational-certification/tests/worth_court_relational_certification/relational/reachability_index.rs) |
| Materialize a hot ability | `.materialized_ability(Ability::reference(), "name", max_pairs)` on an ability whose single allow path takes single steps and transitive steps over relations with a declared `recursive(..)` closure no deeper than the step. Each check is one stored pair, each listing one range; past `max_pairs` the path is evaluated step by step (`authorization_index_fallbacks()`). `schema_catalog()` names it (`AbilityPolicyDescriptor::materialization`), `reachability_closures()` reports its state. | [materialized court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/rebac_transitive_dx/materialized_court.rs), [Relational materialization courts](../crates/worth-court-relational-certification/tests/worth_court_relational_certification/relational/reachability_index/materialized.rs) |
| Declare which features depend on which | Derive `WorthQueryFeatureDependsOn` over an `acyclic` relation from consumer to source, with the family's `refresh` action and `output` reading. Install it with `setup.feature_refresh::<Family>()`. | [Downstream refresh](build-an-application.md#refresh-the-features-downstream-of-an-edit), [feature_refresh courts](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/feature_refresh/refresh_courts.rs) |
| Compose features and install workflow vocabulary | Declare the program with `worth_query_application_program!`. Use `home.workflow_installation::<Spec>(..)` and `retain_workflow_spec(..)` with a signing owner bound to the installed schema. | [Program declarations](build-an-application.md#33-declare-the-program), [workflow vocabulary](build-an-application.md#62-install-the-workflow-vocabulary-once) |
| Exchange an authored program | Open the bounded archive operations through `worth_query_host::packages`. Adopt program revisions on an eligible branch through `home.branches()`. | [Programs and adoption](../workspaces/worth-query/docs/foundations/programs-and-adoption.md), [compiled package example](../workspaces/worth-query/crates/worth-query-certification/examples/ordinary_product_workflow/installed_package.rs) |

## Use requests and retained operations

Prefer the Session action, query or matching handle. Where a handle lends
a request, use it for the admitted operation and retain the explicit
result, original key or continuation needed to retry. Open a fresh Session
or request when progressing a continuation so the installed principal and
disclosure can be admitted again. A retained basis pins the data selected
for observation. The caller still needs the installed read authority for
that observation. See [principal and request scope](build-an-application.md#51-who-is-asking-principal-and-request-scope)
and [retained capability commands](build-an-application.md#68-retain-capability-commands-instead-of-reissuing-them).

## Known gaps

### Directory Home continuation limits

- Directory restart restores the durable startup and continuation families
  described in [After a crash](application-home.md#after-a-crash-or-unclean-close).
  Observe retained state and reacquire the relevant authority after open.
  Memory state lasts for the life of its Home.
- Desktop temporal pumping needs the running application. OS wake while
  the desktop process is stopped belongs to the application integration.
- Standalone Bridge embedding, raw graph composition, replay and storage
  maintenance have their own authority and support posture. See
  [Advanced native entrances](api.md#advanced-native-entrances) before
  composing a platform runtime.

### Environment fork limits

- A fork starts from the live head of its Session's branch, or from a tag with
  `ForkOrigin::AtTag`. Starting from a recorded time is not available yet.
- A fork shares its Home's Signal basis. The Home owns conditional definitions,
  Signal clock advancement and scheduled wake delivery.
- A sandbox dry run rehearses same-schema adoption of a rostered successor, with
  backfill, invariant revalidation and branch-local queries. The report's
  `MigrationPlanDigest` fingerprints the source and successor program revisions.
  Cross-schema dry runs are deferred to the branch-scoped transition follow-up.
- A resource created inside a fork has no grant in the live Home, so the fork
  ceiling refuses ability checks scoped to it.
- A Memory Home's forks last as long as the Home does.
- A live fork handle holds its Home open. A close refusal reports it as
  `EnvironmentFork` through `retained_branch_holder()` and returns the Home for
  retry. Directory preserves a recorded fork when its handle is released.
  Settle a Memory fork before closing its Home.
- A promotion is one merge commit of the target whose records are the target's
  own, so discarding the fork afterwards takes nothing the target reads. A key
  promotes only the fork head it was allocated at; recovering an unused key
  records it as never committed.

### Atomic derived settlement

Merge, merge approval, cherry-pick, revert, reapply, and fork promotion publish
authored changes and settlement-coupled producer outputs in one composite commit. A producer refusal
leaves the branch head unchanged and the settlement can be retried. Recovery
finishes an interrupted publication once. Subscriber callbacks run after branch
coordination is released. A family can install a `merge_only` fresh producer
for each applicability whose ordinary operation reconciles identity using a
predecessor or prior output relation. The fresh operation can replace its own
relation sets during coupled settlement or standalone publication by declaring
their kinds in `unlinks` and emitting the complete desired links through
`writer.link`.
Declare
`settled_upstream_families = &[UpstreamFamily::IDENTITY]` on the settlement-only
producer and connect its strict prerequisite using the output graph. Call
`reader.current_output::<UpstreamFamily, _>(&upstream_scope)` before reading its
output fields or relations, including keyed owned children. Query checks each
entity against the publication that settled earlier in this wave or passed
verification on the staged merge. Every supported case of a declared
upstream family needs a canonical fresh producer. Cross-family dependency
cycles refuse installation, and instance cycles refuse atomic settlement.
See [fresh producer bindings](../workspaces/worth-query/docs/foundations/branches-and-previews.md).
[Merge court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/causal_merge_dx/atomic_merge_court.rs),
[pick, revert, and approval court](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/causal_merge_dx/patch_court.rs),
[publication and recovery courts](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/causal_merge_dx/settlement_publication_court.rs).

### Branch merge limits

- Branches retain the common history needed to merge. An open merge review owns a Store frontier pin that survives Directory reopen. A materialized candidate has its own frontier pin and must still select its recorded head at approval. Settlement and cancellation release both pins and retire the candidate.
- Merge and fast-forward require both branches to settle their active workspace gestures and application recovery claims. Revert requires settled recovery and refuses commits that recorded external effects or committed application aftermath. Use the original branch's recovery or forward compensation action.
- A declared relation payload field can be initialized on the new link or written by an operation that declares `operation_write_relation_field(..)`. Read the field in the decision, then pass its edge and the encoded value to `writer.write_relation_field(..)`. Merge, pick and revert reconcile payloads by their column policies. A merge review can resolve a contested edge payload with `RelationResolution::KeepBothWithPayload`.
- Tags are immutable workspace bookmarks. They still resolve after merge, fast-forward and Directory reopen. The Home's branch ancestry and exact history cursors expose the retained history from the selected head.
- Match each `next_unresolved(..)` result exhaustively. `MergeConflict::Value`
  takes a side through `resolve_field(..)`. `MergeConflict::Relation` uses
  `resolve_relation(..)` to select a side or replace the contested payload.
  `MergeConflict::Lifecycle` uses `resolve_lifecycle(..)` to accept deletion,
  restore the modification, or restore it with the owned ancestors. Use
  `resolve_naming(..)` for `MergeConflict::Naming`. Conflicts without a typed
  choice, such as workflow disagreements, return `Unresolvable` on proposal.
- `seal(..)` and `approve_merge(..)` validate all ten Graph Integrity Laws,
  owned cascades, and installed commit invariants on the resolved candidate.
  A cycle or a missing required parent refuses the operation without moving
  the target. `ReviewPacket` v2 binds each recorded choice, the pinned heads,
  and the reviewed delta in its canonical SHA-256 digest. An altered digest
  refuses with `StaleReview`. If either head moves, propose and review again
  after `ReviewedTargetMoved` or `SourceMoved`.
- `export_review_archive(review_id)` exports a proposed review, every commit its
  source has that the target does not, and the content those commits name,
  under whole-product disclosure. It answers the bytes and the digest to send
  by a path the importer trusts, and records an audit entry. Existing relation
  payload edits, cherry-picks, and reverts travel as authored changes. The
  importing Home validates their canonical Native bodies and recomputes
  producer-owned outputs according to its installed merge policy. Encoding
  and admission charge the request's memory budget. A source whose history
  was imported or touches workflow or persistently named records refuses
  `ReviewSourceNotPortable`.
- `import_review_archive(bytes, digest)` admits an archive only under a digest
  the caller trusts and the target's own program epoch. The Home must retain
  the exact history it stands on, at the reviewed target head: an unrelated
  Home refuses `ReviewArchiveFrontierMissing`, a moved target
  `ReviewedTargetMoved`. Each commit is authored again by the importer under
  the Home's rules on the branch `import-<digest>`, with new identities, and
  the review drafted from them must encode to the sealed packet
  (`ReviewArchiveForged` otherwise). The review and its import audit are one
  custody record; it is approved like any other. A refused import keeps
  nothing; one whose process died leaves only its branch, to delete and import
  again. A Home that holds the archived commits refuses `ReviewArchiveHeld`.
  Certification reconstructs archives with `worth_query_cert_replay`'s
  `replay_review_archive`; the import never replays them.
- A merge session and its conflict choices apply only in the Home that issued
  them. Keep the review ID and call `resume_review(..)` after a Directory Home
  reopens cold. Recorded choices and authors survive reopen. With
  `require_distinct_approver()`, both Memory and Directory Homes reject approval
  by a proposer, resolver, sealer, or submitter. A checkpoint can retire a
  cancelled review once one of its branches
  is deleted. Imported reviews retain their origin receipt for duplicate
  detection, and the audit log retains its original sequence.
- A merge, a pick and a revert cover the whole product, so each needs the read and
  merge abilities. A diff and a preview need the read ability. S8 scoped
  disclosure includes only admitted subjects, fields, and edges whose endpoints
  are both disclosed. Hidden edits and conflicts leave the scoped answer
  unchanged. Commit validation uses the whole candidate's applicable rules.
- Use `session.branches().has_open_obligations(branch)` to inspect Query custody
  with whole-product disclosure. A fork session can inspect its own custody with
  `has_open_obligations()`. Merge, promotion, pick, revert and branch close
  refuse while the participating branch owns work that must settle locally.
  Scoped previews disclose only their declared subjects. After fork lease expiry,
  the forker can settle a retained original with `with_expired_fork_original`.
- `cherry_pick(..)` and `revert_commit(..)` take the change between a commit and one
  retained parent. Where retirement folded either into another commit they answer
  `HistoryUnavailable`. A branch or tag at each end of the change keeps it.
- A preview, merge or proposal of a source whose merge into the target stands
  reverted is refused with `PreviouslyUndoneMerge { undo_commit }`;
  `reapply_undone_merge(into, expected, &undo_commit)` applies it again under new
  identities. A scoped preview does not consult it.
- Promoting admits every change of the fork again under the promoter's live
  authority: the merge ability, or the program's reach over each record the fork
  touched (`RebacReachInsufficient` otherwise).
- Reach covers merges, approvals and promotions. Picks, reverts, reapplying an undone
  merge and resolving or sealing a review need the merge ability.
- A restored record has an identity of its own. Edges cut with it are restored onto
  it, and a column that named it by value conflicts.
- A merge or directed patch settles the complete owned-child change. A retained
  edge whose endpoint is being retired conflicts. Relational also refuses
  split ownership, orphaned children, and cascades outside the reconciled
  change. A reverted cascade restores its structural edges onto the new
  generations.
- A two-parent merge applies the target-relative change to ready managed index
  sources and routes its verified predicate notices on the target branch.
  Managed watches refresh through their normal authorization checks.
- Full diffs and merge previews show persistent naming changes as
  `SemanticChange::Naming`. Births and supported lineage transitions travel
  with the named records through merges, promotion and directed patches. A
  split opposed by an amendment and independent births of one name report
  `NamingConflict`. In a review session, call `resolve_naming` with the
  conflict's `NamingResolutionPosture` to select a lineage. Scoped reads
  disclose only their authorized record projection.
- Histories that require materializing an already-retired incoming carrier
  remain conflicted. Rerunning a producer with a new discriminator requires
  derived-output recomputation.
- Branch settlement carries authored changes and derives eligible outputs on the
  target. Fresh-evaluation outputs are set aside when their producer wrote the
  whole commit or their origin is recorded by atomic settlement. History-dependent
  families remain subject to `DerivedOutputDependsOnHistory`. Mixed commits
  without settlement-coupled origin records can still be refused with
  `DerivedOutputMergeNotYetAdmitted`. Both branches run one program at one revision.
  A branch on another revision is refused with `ProgramVersionMismatch` until it
  adopts the target's.
- A source with an inbound-capable dispatch still awaiting its completion is refused
  with `ExternalDispatchUnsettled` until the callback settles it where it was sent. A
  plain outbound-only dispatch has no per-branch settlement record yet and is not
  consulted. A
  commit that sent an external effect is never reverted (`ExternalEffectCannotRewind`);
  a forward compensating action answers it.
- An instance with an approval whose operation has not run is refused with
  `WorkflowApprovalUnperformed`. The operation runs where it was approved, or the
  instance is cancelled, and the branch is merged after.
- `merge(..)` always records a merge commit. `fast_forward(..)` is the operation
  that moves the serving branch without one.
- A branch that requires a review packet through `require_bound_review_packet()`
  takes only `approve_merge(..)` of a sealed draft; a direct merge is refused.
- The catalog watch delivers branch operations' settled changes in-process. A
  write to a branch's records is delivered by the existing commit watch.
- A tag and a protected branch's rules are recorded with the Home. On a Memory
  Home they last as long as the Home does.

### Open capability gaps

- **Causal merge settlement.** The applied settlement selects declared outputs through their retained
  lineage, including transitive dependents. History-dependent
  producers need to model any history that must survive a merge as authored
  input. Installation cannot tell a read that guards an overwrite from one that
  feeds it, so a producer that adds to a field it overwrites must not declare
  fresh evaluation. `preview_merge_impact(..)` compares declared read contracts.
  A governed comparison of downstream query results on an unpublished merge
  candidate remains open.
- **Conditional nodes in a merge.** A conditional operation's inputs merge as
  authored records, and the merged commit drives its selected arm through the
  Signal clock as any commit does. A branch that still holds a checked-out
  conditional cleanup resource is refused by obligation custody
  (`ObligationUnsettled`) until the resource is released. Reconciling arms'
  projected outputs is not wired into branch merge: the verified
  `worth_merge_algebra::conditional_node_merge` kernels
  (`reconcile_active_arm`, `retire_inactive_arm_projection`) have no production
  caller until a reversible arm projection exists.
- **Durable change-stream resume.** `home.streams().performed_publication_page`
  carries a live World catalog cursor with owner, allocation and revision
  affinity. `session.branches().open_change_stream(branch, after.as_ref())` reads a
  bounded, exact page of first-parent publication coordinates under fresh
  whole-product disclosure. Advance with the returned checkpoint until
  `page.caught_up()` reports that the selected head was reached.
  A retained checkpoint can resume after Directory
  reopen and on a fast-forwarded serving branch. Typed effect-query cursors
  acknowledge within a live Bridge window, and their authored payloads need a
  durable Query effect owner before they can be resumed across reopen.
- **Workspace and preview diagnostics.** Exact product ancestry follows the
  retained World parent links. Workspace undo, redo, checkout and named
  history are deferred to Semantic Git Phase 3. Bridge's last action, route
  and evaluation reports are operator Home observations. Use the governed
  `compare_preview_to_main` lineage read for application-visible comparisons.
- **Correction history references.** Decl owns `HistoryRefValue` and the
  execution history owner generates its opaque references using World
  occurrence blinding. A correction receipt needs a conversion at that
  disclosure boundary. Copying a receipt coordinate into the opaque value
  would produce a different reference.
- **Folds outside committed ordinary reads.** Capability-governed Parents have
  no fold door. A coupled
  decision whose applied candidate changed the folded Source is refused,
  because an applied read builds no maintained root.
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

### Compose World with an admitted application Home

A custom platform composition must use the admitted World and Home
ownership boundary. See [Current durable Home composition boundary](build-an-application.md#current-durable-home-composition-boundary)
for the supported topology, custody and recovery contract.

<a id="before-you-conclude-a-capability-is-missing"></a>
## Find a capability

1. Find the task above and follow its guide.
2. Generate the [local facade API docs](api.md#9-reading-the-reference-documentation-rustdoc)
   and check the named handle or declaration.
3. Search the [compiled examples](#api-reference-and-examples) and the
   [Bank reference application](../workspaces/worth-query-bank-world).
4. Check the [known gaps](#known-gaps) for the selected medium and lifecycle.

### Which source wins

Use the shipped facade signature for callable API and its governing
contract for behavior. Use the runnable example for a working call
sequence. If these disagree with the index, include the conflicting names
or links when you report it.

## Reporting a gap

Describe the task, the facade and example you checked, the intended
authority and medium, and the smallest missing behavior or typed refusal.
The platform owner can then identify the supported path or the missing
capability.

## API reference and examples

The [API map](api.md) lists public entry points and the commands to build
their rustdoc. Use these source examples, which compile as repository
examples, facade doctests or external courts.

- [Program-typed Home and workflow installation](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/workflow_birth_time_dx/home_facade.rs)
- [Typed actions, queries, watches and Directory reopen](../workspaces/worth-query/crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/unified_hard_dx/courts.rs)
- [Authored workflow and approvals](../workspaces/worth-query/crates/worth-query-certification/examples/authored_workflow/main.rs)
- [Ordinary product workflow and packages](../workspaces/worth-query/crates/worth-query-certification/examples/ordinary_product_workflow.rs)
- [Reference application guides](api.md#33-runnable-examples)
