# WORTH Features & Capabilities

A plain-language map of what WORTH can do. Use this when planning new features, designing apps, or reviewing changes so you know what the platform already gives you and which existing systems a new change needs to coordinate with.

Each entry explains **what the feature is for**, **how it works at a high level**, and **when other work needs to tie into it**. When a change adds a public capability, update this catalog and the [Capability Index](docs/capability-index.md) together. Use the index for exact entry points, [Build an Application](docs/build-an-application.md) and [Build a Web Service](docs/build-a-web-service.md) for runnable examples, and [Use an Application Home](docs/application-home.md) for persistence and lifecycle.

---

## 1. Storage, Persistence & Lifecycle

### Crash-Safe Local Database (Memory & Directory Homes)
WORTH runs every application either in memory (for tests and ephemeral work) or on disk as a crash-atomic `.worth` directory with a single-writer lock, backed by WORTH's own native WAL, LSM, buffer-pool, and aspect-native storage engine. Both modes share the database contracts. Use a Directory Home to exercise crash recovery and cold reopen.
- **Tie in when:** Adding any new durable state — it must persist inside the same atomic commit barrier and survive a cold reopen identically to memory.

### Atomic Initial Population
A fresh Memory or Directory Home can publish its initial graph in one commit.
Declare the seed size to fund opening separately from interactive requests.
Directory Home publishes large artifacts through one journal manifest so a
crash cannot expose half of the seed.

### Envelope-encrypted secret fields

Declare `SecretField<T>` for a branched record column containing a credential or other
secret. The Home requires a key provider and seals the value before publication.
Ordinary reads, diffs, and merge reviews expose a salted commitment, key
version, and scope. A reveal requires both the entity's Read ability and the
column's separate secret-read ability.

An operator activates a new key version with the provider. A session with the
global `RotateSecrets` ability can rewrap the scope's keys at its current branch
head without changing the commitments. Retained revisions and other branches
continue to require the key versions recorded in their envelopes.

### Checkpoints & Fast Cold Reopen
Instead of replaying an entire history log on every startup, WORTH writes periodic whole-database checkpoints that capture every layer (data, branches, indexes, workflows) at once. A Directory Home can start recovery from a retained checkpoint instead of replaying history from the beginning.
- **Tie in when:** Adding any new durable subsystem state (metadata, leases, indexes, counters) — checkpoints must include it so reopening from a checkpoint never drops it.

### Atomic Schema & Program Upgrades
When an app ships a new version of its schema or rules, WORTH can upgrade an existing `.worth` directory atomically at startup (or compare/adopt a new version on a single branch first). Recovery preserves the old version until the durable commit point and completes the recorded upgrade after it.
Directory Home upgrades can install a successor Signal topology while preserving runtime-authored conditional definitions. The successor rebuilds derived pages from authorized branch state under its own schema and program version. WORTH refuses an incompatible conditional declaration before either head changes.
- **Tie in when:** Changing stored record shapes, relations, indexes, workflows, or binary encodings — upgrades must declare an explicit transition and never silently reinterpret old bytes.

### Budgeted Disk Cleanup (Reclamation)
Deleted branches, cancelled edits, old history, and orphaned drafts accumulate on disk over time. WORTH includes a mark-and-sweep disk reclaimer that frees unreachable storage inside a caller-chosen time/work budget without disturbing live readers.
- **Tie in when:** Introducing anything long-lived that points to older data (a branch, merge session, bookmark, or archive) — register it as a live root so cleanup never deletes data it still needs.

### Parallel Reads on a Pinned Snapshot
Share `Home<P>` across threads and use a session snapshot to read one committed
revision while the branch advances. Each reader uses its own request budget
and admits the current principal and grants. An owned session's snapshot keeps
the Home and its read basis alive until the snapshot drops.

A natively maintained managed index can use a Source that requires a READ
ability. A Parent reading through a pin uses the Source at the pinned commit
and checks authority at the pinned commit and the current branch head. A
row-disclosed Parent checks the row ability at both bases. Other Parents check
the Source READ ability.
Use `session.ensure_managed_index_ready::<FindItems>(scope_key)` to prepare the
index before pinning, then call `snapshot.query_indexed(intent)`. Generic
readers can use `WorthQuerySessionReadBasis` for head or pinned queries and
installed readings. A managed Source provider can lend an optional attachment
with `row.with_optional_content(..)`. An absent attachment skips the callback.

On Memory and Directory Homes, `session.run_and_pin(..)` returns the mutation
result and a snapshot of the revision it committed. Directory Homes commit
the frontier pin in the same WAL member as the mutation, so recovery preserves
the pinned storage until the lease is released.

### Durable Frontier Pins (Snapshots That Survive Restarts)
Applications sometimes need to freeze an exact point in time across the whole database — for example, for a long-running report, a branch base, or an offline export — without holding an in-memory lock open. Frontier pins save that point durably so cleanup cannot prune it until the pin expires or is released.
- **Tie in when:** Building long-running reads, forks, or multi-step merge reviews — hold a frontier pin while the work is active and release it when done.

### Large Binary Blobs & Chunk Trees
For files, CAD meshes, images, or other large binary payloads, WORTH stores content-addressed binary blobs outside normal table rows. Identical chunks are deduplicated automatically and cleaned up only when nothing references them.
Use `home.blobs()` for named objects on Directory and Memory Homes. Stream uploads, attach metadata, read byte ranges, and paginate by key prefix. [Work with named blobs](docs/application-home.md#named-blobs)

Use `BlobField` for bytes governed by an application record. A principal with
`StageBlob` can stream an upload through `session.blobs().begin_stage(..)`.
An action binds the resulting staging ID to a declared column with
`attach_staged_blob` and consumes the pending attachment with `write_blob`.
The committed receipt includes the immutable reference, including on a keyed
retry. An unattached upload expires 15 minutes after it finishes.
Read the selected object with `open_field_read` under current field disclosure,
including when the field is selected from a pinned snapshot.
Use `reclaim_unreferenced(budget)` to sweep expired uploads and objects outside
the live branch heads. A pinned snapshot defers that object sweep, and an open
reader keeps its selected bytes available until it closes.

WORTH HTTP accepts multipart actions and durable, principal-owned resumable
uploads. Download routes stream relational fields with conditional requests
and byte ranges under the same field disclosure rules. [Serve files over HTTP](docs/build-a-web-service.md#upload-files-and-serve-byte-ranges)

- **Tie in when:** Merging branches, exporting offline review bundles, or running disk cleanup — blob references must stay reachable across merges and be bundled when moving data to another database.

### Storage Health, Online Integrity Scrubbing & Offline Verification
WORTH reports storage health and scrubs data integrity online in resumable, byte- and time-budgeted steps with streaming NDJSON. Use `worth-devtools store` to inspect a closed Store Format v1 directory, verify its selected data, list committed blobs, or preview recovery. [Inspect a Store directory](docs/store-inspection.md)

### Clean Shutdown & Close-Blocker Reporting
Closing a database refuses cleanly if active sessions, live watches, gestures, or open branch leases are still holding resources, and tells you exactly what is blocking shutdown instead of hanging or silently leaking work.

At the physical Store boundary, fencing closes admission before draining active operations. Idle physical runtime handles can survive shutdown and the directory can reopen immediately after a successful close.

- **Tie in when:** Adding any new long-lived handle or background lease — register it with close custody so shutdown accounts for it.
- **Lifecycle registry (v2 relational core):** a `worth_relational::Home` reports `lifecycle()` as `HomeLifecycle` (`Open`, `Closing`, `Sealed`, `Closed`). One public table per kind — `CommitLifecycle`, `HomeOperation` and `EntityLifecycle`, each with `ALL` and a `spec()` — states for every operation which states admit it (`Fence::admits`), whose rights decide it, which branch-protection flags refuse it, what it publishes and what a concurrent change can refuse it with. Every mutating entry point is admitted through its row, so a closing home refuses new work, still drains effect reports and gesture cancellations, and keeps checkpoints and the close itself admitted. A refused operation is refused before it does any work: `fire_due` and a keyed run answer `HomeClosed` on a closing home before listing schedules or claiming the key.
- **Principal-bound replay (v2 relational core):** `Home::cherry_pick`, `Home::revert_commit` and `Home::reapply_undone_merge` take `by: Option<ReplayAs>` and `note: Option<CommitNote>`, one entry point per operation (`by: None` is a trusted replay). With `Some(ReplayAs { actor, source })` the table's `SourceRead::WhenPrincipalBound` requires the actor to read `source`, whose history must hold the commit, and the replayed commit passes the actor's own write authorization on the target, so a replay never lands a row the actor could not write directly. The host's `session.branches().cherry_pick(..)` and `revert_commit(..)` replay bound to the session principal.
- **One writer per branch (v2 relational core):** each branch of a `worth_relational::Home` has its own writer lane. A commit on one branch never waits for another branch's commit, sync or derived work: memory-only work stays visible at once while a durable branch waits on its own fsync, and checkpoints and environment forks copy while every branch keeps committing. Merges in opposite directions never deadlock.
- **Row-rule rollout (v2 relational core):** when a program changes its invariants, unique constraints or exclusive groups, every branch whose rows were checked against the old set is reported pending until `reconcile_branch` checks it, in parallel across branches. A ratchet home keeps accepting checked writes to pending branches; a strict home refuses them. A merge from a pending branch is checked against every rule before it lands, undo takes a reconciliation back, and a watch fires when the whole fleet is reconciled.
- **Safe environment forks and effect custody (v2 relational core):** an environment fork starts inert — nothing it enqueues reaches a real provider until it is opted in, fully or for chosen destinations — and its idempotency keys carry its own home id, so it never collides with production at a shared provider. A revert never takes back an effect that may already have been sent, and a blob whose bytes rotted on disk is refused as corrupt, naming the chunk.
- **Live disclosure posture (v2 host):** a `worth_query_host::PinnedSnapshot` re-reads its pinned commit under the principal's current authority, so a revocation, a denial or a lapsing grant window reaches snapshots taken before it at their next read, and `disclosure_fingerprint()` hashes only that authority posture (the principal, the branch, and the durable authority lanes that reach them, plus the branch's relation epoch under a policy that reads relation edges): data commits and authority changes about other principals never move it, a change reaching the principal or its groups does, and so does moving a relation edge that can decide disclosure. `worth_relational` owns the posture and derives it from durable rows, so it survives replay, reopen and crashes unchanged with no host-side record; `Governance::watch_postures()` is told of each move.

### Deterministic Clocks, Local Civil Calendars & Work Budgets
WORTH bans ambient system clocks (`now()`) inside core code and threads a single controlled clock plus explicit work, memory, and cancellation budgets through every operation. It also includes a full local civil calendar engine (supporting TZif, POSIX rules, Windows time zones, and fixed UTC offsets without silently falling back to UTC) that travels with the Home's trusted clock so capability windows and business-day schedules evaluate deterministically.
- **Tie in when:** Adding deadlines, expiries, business-day rules, retries, or loops — always use the platform clock/calendar and check the caller's budget and cancellation token.

### Directory Store Cache and Budgets

Directory Home integrators can set `frame_cache_bytes` in `StorageBudgetConfig`
and supply the validated `StorageBudgetEnvelope` when opening the Home. The
default is 64 MiB. The sharded physical frame cache serves materialized record
reads and invalidates extent ranges when the allocator releases them for reuse.
`storage().cache_stats()` reports capacity, resident bytes, pinned frames,
hits, misses and evictions. `storage().storage_budget()` reports the admitted
frame and WAL budgets. [API entry points](docs/capability-index.md#home-handles)

### WAL Group Commit

Directory Store coalesces concurrent ordered-journal bundles into one WAL write
and barrier under a configurable policy. The cohort waits for the strongest
barrier requested by its admitted bundles. The cohort leader assigns each tail
append the next journal position in queue order. Pinned physical journal readers
can keep reading their selected root during an in-flight WAL sync.

### Resumable Exact History Cursors & Publication Journal
Beyond reading the current head, apps can open resumable exact-history cursors against any retained basis and page through the canonical performed-publication journal without scanning the whole database or risking lost positions across calls.
- **Tie in when:** Changing commit formats, branch retention, or disclosure rules — keep historical cursors fail-closed on pruned history and disclosure-safe on every page.

---

## 2. Data Model, Graph Laws & Indexing

### Global Records and Branch-Local Records
Declare global fragments for Home-wide records. Every branch reads the same
live global state through `session.global()`. Global actions enforce native
unique constraints and authorize against global grants. Use an exact snapshot
revision to make a commit conditional on the global head. Sandbox sessions can
read global records under their grants. Directory Homes recover global commits
from their journal and checkpoints alongside branch state.

The principal registry onboards and revokes identities once for the entire
Home. Branch resource grants refer to global principals by key and follow the
selected branch. Requests using pinned data still use current principal
status and current branch grants. A governed whole-result view of a global
principal wakes only for commits that touch its rows, grants or grant
subject, and for every branch commit after a registry change.
Global onboarding and status changes use global directory grants.
[Onboard principals at runtime](docs/build-an-application.md#onboard-principals-at-runtime)

Cross-branch projections reduce one value per key over every branch, and
their invariants refuse any head move that would break them: commits, merges,
undo and redo, forks, fast-forwards and deletes. A fork shares its parent's
contributions without copying them and costs the same whatever it inherits,
a commit maps only the entities it touched, and Directory Homes rebuild the
projection from branch heads on reopen. Results are disclosed only to
principals holding the projection's ability on the key's global record; a
global record cannot be deleted while a live branch references its key; and
promoting a fork, then discarding it, never reports a promoted key as
reclaimed.
[Cross-branch projections and invariants](docs/build-an-application.md#cross-branch-projections-and-invariants)

### Entities, Aspects & Partial Edits
Records in WORTH are entities whose fields are grouped into typed "aspects" (supporting booleans, integers, exact arbitrary-precision integers & rationals, decimals, canonical finite floats, strings/interned symbols, dates/timestamps, UUIDs, inline bytes, optional records, and marker-only records). You can edit individual fields without rewriting whole rows, and every record carries a generational identity so deleted slots are never confused with newly created ones.
- **Tie in when:** Referencing records across branches or restarts — use declared unique keys or Persistent Names rather than raw internal slot IDs.

### Consumer-Extensible Types (Wired All the Way to Foundational Values)
Applications aren't locked into built-in scalar types. Consumers can define their own domain types — custom vocabularies/enums, typed newtypes, order-preserving binary index keys, custom binary `ContentFormat` payloads, custom persistent-name roles and discriminators, custom index/summary domains, and custom merge policies — and wire them all the way down into WORTH's foundational value, canonicalization, and wire-shape layer (alongside built-in exact math types like big integers and rationals, and bounded vector/surface geometry primitives). That lets domain-specific types participate natively in storage, unique keys, ordered/spatial indexes, expression filters, persistent naming, and branch merges without dropping down to opaque byte blobs.
- **Tie in when:** Adding a new foundational value family, index key encoding, or serialization rule — ensure consumer-extensible types keep deterministic canonical bytes, order-preserving binary keys, and strict decode validation across every layer.

### Mutually Exclusive Variants (One-Of Aspect Groups)
When a record can be in exactly one of several typed shapes (like a CAD curve being either a Line, Arc, or Spline, or an order being Draft vs. Shipped), WORTH enforces at commit time that zero or multiple shapes can never coexist on the same record, and switches between shapes atomically. A one-of delta skips equal values and can retract the active case in an optional group with an admitted removal grant. Schema-only fragment loans let several operation and capture bindings share typed readers and writers under their own grants.
- **Tie in when:** Writing batch edits, branch merges, or migrations that change a record's variant — sibling variant data must be cleared atomically.

### All 10 Graph & Relation Integrity Laws
Relations between records aren't bare foreign keys — WORTH natively enforces 10 graph rules at commit time: **cardinality** (min/max links), **acyclicity** (no cycles), **self-edge rules**, **uniqueness**, **deletion rules** (block vs. cascade), **cross-context boundaries**, **symmetry**, **orbits** (closed cycles), **same-partition endpoints**, and **minimum reachability**. Violations come back as structured errors naming the broken law.
- **Tie in when:** Merging branches, cherry-picking, reverting, or migrating schemas — all 10 laws must hold on the combined graph, not just on each branch separately.

### Owned Parent-Child Trees & Keyed Cascade Delete
When child records belong exclusively to a single parent (like line items on an invoice or edges on a sketch), WORTH enforces single ownership, indexes children by `(parent, key)` for fast lookup, and deletes the entire subtree atomically when the parent is deleted — while still refusing if an outside protected relation points into the subtree.
- **Tie in when:** Merging concurrent edits against a parent deletion or moving children between parents — merges must never leave orphaned children or split a child between two parents.

### Unique Fields with MVCC Phantom Protection
Declared unique fields (like SKU codes, email addresses, or part numbers) are checked via an equality index and guarded against concurrent inserts on the same branch so two simultaneous commits can never create duplicates.
- **Tie in when:** Matching records across branches during a merge — compare canonical key bytes, and re-verify uniqueness against the target branch head.

### Fields on Relation Edges (Relation-Owned Payloads)
Metadata that belongs to a link itself — such as a quantity on a Bill-of-Materials edge, a weight, or a role — can live directly on the relation edge instead of forcing you to invent an extra join table. Edge fields can be queried, read in invariants, and indexed.
- **Tie in when:** Diffing, merging, cherry-picking, or migrating relations — reconcile edge payload fields alongside whether the edge exists.

### Bounded Graph Traversals (Walks, Closures & Reachability)
Applications can walk forward or backward across relations, compute transitive closures, check reachability, and inspect neighborhoods inside explicit depth and work limits — without writing N+1 query loops in app code.
- **Tie in when:** Adding new access-control rules or live queries — traversals must respect row-level visibility and feed touched edges into live invalidation.

### Persistent Orbits & Connected Components
WORTH natively maintains two higher-level graph structures: **Orbits** (cyclic rings of edges, like face loops in geometry) and **Connected Components** (undirected clusters, including over projected multi-sided items like front/back shell faces). Both update incrementally and support persistent group naming.
- **Tie in when:** Merging two branches that connect or split components or alter orbit links — maintained components and orbits must stay exact after 2-parent merges and cold reopens.

### Derived Relations & Incremental Incoming Totals (SUM / COUNT)
You can declare virtual relations built by composing, reversing, unioning, or intersecting base relations, and maintain automatic incremental `SUM` and `COUNT` totals across incoming edges without maintaining denormalized counter columns by hand.
- **Tie in when:** Merging branches or upgrading schemas — derived relations and totals are derived truth (never field-merged directly) and must recompute cleanly from merged base edges.

### Persistent Naming (Surviving Splits, Merges & Edits)
In domains like CAD, biology, or legal documents, an object can split into two pieces, merge with another, or be regenerated while downstream references still need to follow it. Persistent Naming assigns stable 32-byte names derived from provenance (origin, role, parents, canonical discriminator) and records a canonical lineage history (`Create`, `Preserve`, `Split`, `Merge`, `Retire`, `Restore`) that resolves unambiguously even after rebuilding indexes from disk.
- **Tie in when:** Merging branches with concurrent splits/amendments or adding new named producers — resolve naming via lineage rules (never silent value matching) and never use unstable floats or slot IDs as discriminators.

### Augmented Indexes (Ordered, Prefix, Interval, 3D Spatial, Multi-Key Posting Lists & BM25 Top-K), Pinned Reads, Persisted Pages & Fast Summary Folds
WORTH maintains history-independent balanced tree indexes for ordered keys, text prefixes, 1D intervals, and 2D/3D spatial bounding boxes (including exact geometric refinement and non-poisoning infinite/unbounded bounds), multi-key 1→N posting-list managed indexes (`WorthQueryMultikeyIndexDomain` / `WorthQueryMultikeyIndexAdapter`) with exact, AND, OR, ordered range, and deterministic quantized integer BM25 top-k ranked probes (with branch-and-bound block upper-bound pruning and authorized-only corpus statistics), and also lets apps inject runtime-configured custom index providers through `HomeConfig`. Those same trees maintain associative **monoidal summary folds** (such as running inventory totals or bounding boxes) readable in `O(log N)` time — including over uncommitted candidate edits and over **pinned historical snapshots** via `snapshot.query(..)` and `snapshot.index::<I>()`. Directory checkpoints seal posting-list pages with content digests and basis, branch, and domain stamps, store each page body as one binary string, and write one index image per live branch head (an older root a reader still holds rebuilds its index from Source if it is read after a cold reopen) as bounded chunks made durable one at a time, so a checkpoint holds one index image and one chunk at a time rather than every index image plus a copy of all of them; a cold reopen reads back only the chunks of the indexes it opens. The first authorized read can use those pages and restore a flat inline Source directly from the checkpoint. Rejected posting material is rebuilt from available authoritative Source data (Arch Law 18).
- **Tie in when:** Running 2-parent branch merges, pinning historical snapshots, or enforcing row-level authorization — index updates must stay incremental across merges, pinned reads must authorize at current branch head while serving the pinned root, top-k statistics must exclude unauthorized rows, and summary folds must refuse partial-visibility subtrees rather than leaking hidden rows.

#### Decision reads and producer index bases

An operation that declares a managed-index read can use
`DecisionReader::index_query_entities::<Binding>(intent)` to receive typed
entity handles and projections in canonical entity-key order. The decision
observes its selected committed or applied basis, including an empty selection
that a staged insert, move, or deletion changes. A ready native index can
apply the candidate's Source delta to its maintained root before probing.

A producer can declare `authored_source_managed_index_reads(...)` for reads
over approved authored Sources during fresh or incremental evaluation. An
ordinary incremental producer can declare `prior_committed_output_index_reads(...)` to read its own
operation's prior committed output alongside the authored changes returned by
`DecisionReader::observed_source_delta::<Binding>(intent)` on a maintained
Source in the same coupled edit. A merge-only producer can declare
`settled_parent_basis_index_reads(...)` to read the target parent's committed
output in a two-parent causal merge. Home opening checks the installed Source,
Parent, and producer together for each declared read.

### Shared Expression Language
A single metered, deterministic expression language powers query filters and workflow rules — supporting numbers, decimals, dates, booleans, and fast case-insensitive text search — without requiring apps to embed an external scripting engine.
- **Tie in when:** Adding new filter rules, computed conditions, or workflow guards — reuse the shared expression engine rather than inventing a separate evaluator.

---

## 3. Reactive Engine, Live Streams & Async Resources

### Native HTTP services

`WorthHttpServer` serves an installed Home over HTTP/1.1 or HTTP/2. Register
typed REST actions, queries, and verified inbound envelopes with
`WorthHttpRouter`. Verify headers before body collection using a synchronous
or asynchronous authenticator. Inbound routes can format authenticated custody
results as protocol-specific responses. The server bounds connections and
request bodies and drains admitted work on shutdown. A shared Home remains
available to its other owners. Use SSE for a resumable stream of current
results or WebSockets to multiplex live queries and keyed observations.
[Build a Web Service](docs/build-a-web-service.md)

### Mutually Authenticated Projection Streams

Serve a declared live query over the native HTTP/2 transport with TLS 1.3 and
client certificates. The SPIFFE mapping supplies the external identity and an
installed admission query checks that principal before the projection request
is decoded. The wire carries the peer's disclosed rows, withdrawals,
peer-local sequence, and signed cursor. Renew the client lease by reopening
with the last cursor. If the server can no longer resume that view, request a
fresh snapshot. The client cache clears on revocation or lease expiry.

Use `WorthNetDaemon` to drive the installed schedule and configured observed
keys, dispatch bounded recovery work, and drain the network and maintenance
through one shutdown handle.

### Ephemeral Observed Channels

Install a `WorthObservedChannel` for keyed samples such as liveness and queue depth. On Memory and Directory Homes, `session.observed().publish::<Channel>(sample)` uses the declared ability on the sample's entity key. A channel keeps the latest compact payload per key and refuses new keys at its declared capacity. Reads report `Fresh`, `Stale`, or `Absent` using the Home's monotonic clock. Equal payloads renew the deadline without changing the payload dependency, and timestamp readers see a later observation time.

An `ObservedReader` lends read-only access. A key-scoped watch wakes on change or when the controlled Home clock reaches the scheduled deadline. Samples are process-local Signal inputs. Directory reopen starts each channel empty.

### Glitch-Free Reactive Graph & Aspect-Level Invalidation
Under the hood, WORTH tracks exactly which fields and aspects each derived computation or query reads. When a commit changes an unrelated field on a record, downstream computations and listeners that don't depend on that field are skipped automatically without intermediate "glitch" states.
- **Tie in when:** Adding new derived views, conditional rules, or indexes — declare exact read/aspect dependencies so invalidation stays narrow.

### Early Cutoff & Cached Derived Readings
If a computation re-runs after an input edit and produces an equivalent output (exact match or within a declared tolerance), WORTH stops propagating invalidation further downstream. On-demand read-only **Readings** also cache expensive derived results in an LRU keyed by exact read footprints without changing the database schema revision.
- Derive `MemoFootprint` on a memoized answer and declare abilities and content access inline with `WorthQueryReading`.
- **v2 host:** `PinnedSnapshot::memoized` keys tier-two outputs by recipe, inputs, disclosure fingerprint and footprint row versions, reuses every reading an edit did not touch, and keeps residency within `MemoBudget` (LRU, `Home::memo_stats`).
- **Tie in when:** Caching authorization-sensitive reads or merging branches — governed caches must key by disclosure scope (preventing cross-user leaks), and branch merges/reopens must invalidate stale cached values cleanly.

### Temporal Rules & Scheduled Wakes (All 6 Combinators)
WORTH supports time-based reactivity beyond simple cron jobs: **After** (delay), **AtOrAfter** (deadline), **Debounce** (wait for quiet), **Throttle** (rate-limit), **StaleAfter** (expiry), and **Interval** (recurring, with missed-tick policies like collapse-to-one or catch-up). Apps can ask the database for `next_wake()` so they only wake when something is actually due.
- **Tie in when:** Working with restarts, forks, or desktop apps — volatile debounce/throttle timers reset on reopen (unlike durable workflow deadlines), and sandboxed forks must never fire external scheduled jobs.

### Typed Recurring Rules & Atomic Fire Effects
Declare a durable recurring rule with `#[derive(WorthQueryRecurringRule)]`. The optional `schedule(Binding => Handler)` generates an action to create, reschedule, and cancel rules through `session.run(..)`. An `on_fire` hook authors domain writes and links in the same commit as the schedule advances. Use `prepare_fire` to capture a typed decision and typed `access(..)` to declare the entities, fields, and relations the fire operation reads or changes. A refused effect leaves the occurrence due and publishes none of its writes.
- **Tie in when:** Scheduling recurring domain actions, declare the fire operation's full access and advance due occurrences through `session.schedule()`.
- **v2 host:** `Write::schedule::<A>(name, Temporal)` defines a branch schedule whose firings run the handler registered with `HomeBuilder::on_schedule::<A>` as the principal that defined it on that branch, one atomic commit per occurrence; an occurrence whose definer may no longer see a row its handler reads, or write what it writes, is refused terminally while the branch's other schedules fire; `Home::tick_schedules` and `Home::next_wake` drive it from the home clock with no sleeping.

### Async Resource Nodes & Lifecycle Policies
When data depends on an external service, I/O, or a slow async fetch, WORTH models it as a managed async resource with 12 built-in policy families: exponential backoff with jitter, per-attempt/total/heartbeat/transaction-inherited timeouts, request supersession (discarding stale responses if inputs changed while in flight), 14 revalidation modes, stale-while-revalidate continuity, retention, and loop-safe authoritative writeback into database state.
- **Tie in when:** Discarding preview forks, merging branches, or closing a database — in-flight fetches from a discarded fork must never write back to `main`, superseded completions must never overwrite newer commits, and closing a database must drain or cancel active resources without auto-restarting external calls on reopen.

### Async Arbitrary & Keyed Reactive Nodes (Hierarchical Cancellation)
Beyond isolated leaf resource fetchers, WORTH's Signal engine lets *any* interior or per-key derived node in the reactive graph be async natively. When an upstream input changes or a parent node cancels, WORTH automatically cancels downstream child async computations hierarchically and per occurrence, instead of forcing apps to split a reactive graph into disconnected sync queries plus manual background workers.
- **Tie in when:** Building multi-stage async pipelines or forked previews — propagate parent cancellation cleanly, respect execution budgets, and keep forked async work sandboxed from `main`.

### Coalesced Live Subscriptions, Governed Index Watches & Change Streams
Instead of polling whole tables on every commit, apps subscribe to live deltas, predicate-routed index watches (including governed and break-glass-approved watches), and multi-consumer checkpointed change streams. Multiple UI widgets watching the same query share one coalesced window with backpressure and observation policies (wake only on meaningful changes), and mixed commit+timer streams deliver commits before timer ticks deterministically.
- **Tie in when:** Publishing 2-parent merges, revoking permissions, or adopting preview forks — wake callbacks must run after merge locks release, revocations must re-gate or terminate watches immediately, and change streams must resume cleanly across 2-parent merges.

Installed Signal readings can reuse scoped Directory pages on the current branch through `session.read::<R>`. A subscription can return its already-authorized starting value along with the watch.
- **v2 host:** `Session::live` re-evaluates a declared query under an immediate, debounce or throttle `Pace` paced by worth-signal's gated async obligations, waking only on changes the principal observes, and answers each poll with a `Frame` (`Reset`, row `Delta`s, `Pending`, `Quiet`); `.fold(Entity::FIELD)` also keeps count/sum/min/max of a field over every row the query admits, incrementally over a `ReductionTree`, one O(log N) path per changed row; `Session::changes` streams every changed row on the same frames.

### Live Signal Readings on Named Branches
In Memory and Directory Homes, use `session.branches().live_graph(&branch)` to watch an installed reading on a named branch. Watches deliver meaningful changes and finish with `BranchClosed` when the branch retires or the Home closes. Use `compare_derived_to_target(&branch, &target, &root)` to compare the authorized values and see how many nodes the branch recomputed or shared with the target.
Directory Homes can reuse derived pages after reopening. Each page is bound to its branch head, disclosure scope, schema and program version. Missing or invalid pages fall back to the authorized branch state.

### Diagnostics Tiers & Execution Work Ledger
Every database exposes configurable runtime diagnostics (`Minimal`, `Standard`, `Exhaustive`), structured operator error reports preserving full cause chains, user-facing output demand summaries with the original redacted report and retry hint, and an opt-in **Work Ledger**. The ledger counts invariant evaluations, producer runs, early cutoffs, cache hits, index updates and logical graph reads per operation. The read counters expose how much graph data commits, readings and pinned queries visit.
- **Tie in when:** Adding new refresh engines, merge steps, or index adapters — hook into structured error reports and the Work Ledger so performance regressions and duplicate work show up immediately in tests.

### Governed Inspection & WORTH DevTools
A program can expose schema and governed data inspection for a pinned snapshot, a Home transaction tap that includes settled undo, redo and gesture adoption, and branch history and comparison. The first-party [WORTH DevTools](workspaces/worth-devtools/crates/worth-devtools/src/lib.rs) dock uses these public surfaces to show schema, data, branches, transactions, indexes, authorization, and storage health.
- **Tie in when:** Building an operator view, keep inspection tied to the admitted session and use disclosure-aware reads and branch comparisons.
- **v2 (`crates/worth-devtools`):** `DevToolsDock<P>` is a zero-polling inspector over one `Session<P>`, woken only by commits its principal can observe, with a bounded `TransactionTap` of commits and typed refusals, a `SchemaCatalog`, and a `worth-devtools store` CLI that inspects, verifies, dry-runs recovery and scrubs a closed directory without changing a byte.

### Standalone WebAssembly Signal Runtime
WORTH's reactive Signal engine also compiles standalone to WebAssembly (`wasm32`) for running glitch-free reactive graphs directly inside browser or worker environments with bounded snapshot history.
- **Tie in when:** Changing core reactive graph or snapshot semantics — keep the `wasm32` target compiling with bounded snapshot caps.

### Off-Thread Background Dispatch & Commit Notifiers (No Async Runtime)
Host provides lightweight off-thread background work dispatch and commit notifications so single-threaded desktop UIs never freeze waiting on a commit and never have to poll — without pulling in Tokio or any async runtime, and without holding a Home handle open across shutdown.
- **Tie in when:** Adding desktop UI hooks or long-running Host calls — route background dispatch through Host's thread boundary so Home close-custody is never leaked.

---

## 4. App Authoring, Execution & Workflows

### Declarative Rust Macros, Multi-Domain Packages & Thin `Home` / `Session` Front Door

Query derives require an ability or explicit public access. Program features can register readings with their operations, Home macros accept installation hooks, and action access declarations can specify typed relation payload writes. Application-defined identity roles and variable-length binary column delegates use the same declaration facade.
Action derives supply conventional companion names. Use `worth_query_actions!` to share action coordinates while declaring authorization, access and decision on each action.
Declare scalar initialization and updates with `init_records` and `write_records`. Candidate handlers can upsert required or optional columns with the same call on a newly created or observed row. [Initialize and update record columns](docs/build-an-application.md#initialize-and-update-record-columns)
Applications define schemas, records, variants, relations, queries, query contexts, actions (including `workflow_requirements` and nominal `Row::COL.field` scopes), recurring rules (`#[derive(WorthQueryRecurringRule)]`), principal registries, invariants, indexes, readings, workflows, and resources using generic Rust derive macros with explicit stable wire IDs and auto-derived write/heap bounds, and can compose multiple independent domain packages into one application program. At runtime, everything goes through a single typed `Home<P>` (configured with `with_branch_authorization`, `with_external_effect_transport`, and typed close recovery) and `Session<P>` / `OwnedSession` (including `principal()`, `workflows().enroll_birth`, consistent snapshots for typed queries and derived readings that can pin the exact head from undo or redo, and admitted index folds) organized into cohesive sub-handles (`storage`, `branches`, `inbound`, `streams`, `batch`, `workspace`, `graph`, `live`, `workflows`, `resources`, `schedule`, `compute`, `authority`, `audit`, `recovery`).
- **Tie in when:** Adding any new platform feature — place it on the right existing sub-handle (never invent a separate Home type or leak raw internal handles), give persisted types explicit wire IDs rather than Rust type names, and keep cross-domain role/identity validation intact.

### Atomic Multi-Action Batches (Edit Envelopes)
Multiple independent actions can be staged into a single atomic batch with per-stage preconditions and distinct idempotency keys, committing all-or-nothing in one transaction instead of forcing apps to either risk partial failures or glue unrelated logic into giant mega-actions.

An ordered batch with one upfront stage can select later stages from the applied candidate using `discover_stages_with_output_graph::<Graph, _>(selector)`. Each selected stage can require an output graph that settles in the same commit. Replaying the same caller key and upfront intent recovers the original receipt without running discovery or producers, including after a Directory Home reopens.

Caller-keyed mutations and batches can require an exact branch head with `run_with_key_at_head(..)` or `.at_head(..)`. Obtain an `ExpectedHeadToken` from a commit receipt or by converting the head from a serving snapshot or undo cursor. Directory tokens travel as opaque strings and remain valid across process restarts while the exact head is unchanged. A stale token leaves a fresh key available for retry. A committed key with the original intent recovers its receipt even when the expected head is stale. See [Session handles](docs/capability-index.md#session-handles).

- **Tie in when:** Replaying batches during branch merge or adding new action kinds — preserve per-stage preconditions and idempotency semantics.

### Derived Output Graphs, Readiness Contracts & Topological Feature Refresh
Producers can declare required, on-demand, or discovered derived outputs (like CAD geometry features computed from sketches and parameters) along with explicit feature/producer readiness contracts and required pairs, connected in an acyclic dependency graph. When an input changes, WORTH refreshes affected downstream outputs in topological order, deduplicating diamonds so each feature recomputes at most once, and supports `input_cutoff` to skip unchanged branches.
Coupled occurrence discovery supports typed root paths through named derived relations, including dependencies through a child record. The edit envelope retains the complete selection and publishes the ordered outputs together.

- **Tie in when:** Merging branches with derived outputs — producers opting into causal branch merge must declare a pure fresh-evaluation contract (any needed history must be an authored input), and readiness contracts must stay aligned across schema changes.
- **v2 host:** `HomeBuilder::produce::<W, E>` registers a required producer that settles over every row of `E` inside the commit that changes what it read; a refusal refuses the commit with every coupled output, a missing required producer refuses the open, and a producer reads only its subject row, so its output, disclosed with that row, never carries what another row's scope withholds.

### Commit-Boundary Business Invariants
Apps declare two-phase commit invariants (`prepare_scope` then `evaluate`) that inspect both committed and proposed state — including fragments, persistent names, observed row deltas, incoming-sum aggregates (`typed_incoming_sum` / `summarize_exclusive_incoming`), index summary folds, trusted admission time (`admitted_at()`), and commit origin (`Authored` vs. `BranchSettlement`) — and reject invalid commits and merges with typed domain refusals. A sticky decode veto ensures corrupt data can never be accidentally swallowed.
An ordinary invariant can declare a managed index read and query its committed and proposed roots for each observed scope entity. Its declared touched footprint still determines when it runs.
- **Tie in when:** Adding new record/variant shapes or merge settlement paths — invariants must run on the final merged state with trusted time and origin, and respect the sticky decode veto.

### Pre-Commit Dry-Run, Yielding Compute & Deterministic Parallelism
Apps can dry-run any action through real preparation and invariant checks without committing, run long-running managed computations incrementally in cancellable budget slices, and enable multi-worker parallel partitioned compute that is guaranteed to produce byte-identical outputs and work invoices to single-threaded execution.
- **Tie in when:** Writing parallel reducers or external-effect actions — dry-run must never commit or trigger side effects, and parallel compute must acquire workers only from the platform authority.

### Dynamic User-Authored Workflows
Instead of hardcoding status enums and state machines in Rust, apps can publish, start, propose, approve, and advance dynamic workflow graphs directly inside WORTH — complete with expression-based branch conditions, timeout routing, sticky deadline latches (immune to clock step-backs), and full observable workflow history.
- **Tie in when:** Merging branches that touch active workflows — workflow merges check whether approval evidence went stale or diverged rather than blindly merging status fields.

`SessionWorkflows`, reached through `session.workflows()`, enrolls births and runs conventional and capability operations under the admitted session. An authored birth can link the new entity to the acting principal with `link_to_principal`, or link the principal to the entity with `link_from_principal`. With declared link and principal-read access, WORTH commits the entity, link, and enrollment together.

### External Effects, Outbox Recovery & Signed Inbound Webhooks
Because real-world side effects (emails, payments, hardware commands) cannot be rolled back like database rows, WORTH records external-effect aftermath durably and exposes explicit recovery handles (`inspect`, `safe_retry`, `compensate`, `reconcile`, `resolve`). Signed inbound callbacks/webhooks complete atomically in a single publication with poison-message rejection and deduplication.
- **Tie in when:** Forking sandboxes, merging branches, or rewinding history — sandboxed forks must quarantine outbox and inbound queues, unsettled effects block merges/fast-forwards, and committed effects block history rewind.
- **v2 host:** an external-effect action's `Write::send_effect` lands a pending row of the home effect ledger in its own commit; `HomeEffectLedger` claims, settles and reconciles them (`Confirmed`, `ProvenNotExecuted`, `StillUncertain` — never resending an uncertain one); keyed runs take a windowed or unbounded `RunKey`, the receipt records its run's effect ids in the same commit (retired with it), replays report those effects in their live state, and a windowed key behind the retention watermark refuses `IdempotencyUnknown` rather than running twice.

### Modal Workspace Gestures (Interactive Drag / Edit Previews)
An owned workspace gesture opens a private branch for repeated edits and live preview subscriptions. Batches settle their required outputs on that branch, so callers can query each preview while the parent head stays untouched. Cancelling retires the fork, and a Directory Home reaps abandoned forks on reopen.

When the parent head still matches the fork base, `adopt_and_pin()` publishes a changed gesture as one labeled undo step and tries to retain an owned snapshot at the exact settled head. The receipt's `head_token()` is available from both adoption methods and can drive a keyed write, undo, or redo on the settled branch. A returned snapshot exposes that same head with branch-read disclosure. If the pin is unavailable after adoption commits, `CommittedWithoutPin` carries the receipt for a fresh pin request. Undo and redo navigate the whole gesture, including its settled outputs.
- **Tie in when:** Merging branches or running disk cleanup — active gestures must stay pinned against reclamation and block branch merges until accepted or cancelled.

### Query Post-Read Shaping (Keyset Paging, Aggregates & Rollups)
Queries support stable keyset pagination and server-side collection aggregates, group-by rollups, and derived field shaping so apps don't have to pull entire tables into memory just to count, sum, or paginate.
- **Tie in when:** Applying authorization or disclosure filters — row filtering must happen before rollups and pagination so hidden rows never affect totals or page boundaries.

### Causal Inspection & Audit Trails ("Why Did This Change?")
WORTH tracks provenance natively so apps can ask why a record was observed, why a query result changed between two points in time, what produced a record, and what downstream entities depend on it — alongside built-in per-record history and workflow audit logs.
- **Tie in when:** Exposing audit or provenance to non-admin users — every causal explanation must run through disclosure rules and replace hidden causes with explicit `Withheld` markers rather than leaking or silently omitting them.
- **v2 host:** `Session::commit_log` pages the journaled first-parent history newest first as the principal may observe it, and `MergeReview::landed` (from `SessionBranches::preview_merge`) names every disclosed row a merge would insert, update or remove, merged in memory without writing or forking anything.

---

## 5. Security, Governance & Portable Packages

### Fail-Closed Authorization, Standing Grants & ReBAC (Transitive Reachability & Rooted Capabilities)
Every operation and query must explicitly declare how it is authorized (`PrincipalOnly`, required abilities, or a ReBAC rule) — omitting authorization fails at compile or install time. Abilities and relationship-based access control (ReBAC) compile into one unified engine supporting bounded **transitive reachability** across recursive relations, **batch reverse-reachability** for multi-subject checks, and **rooted capability composition** (anchoring multi-hop capability paths through a governing root entity such as `Site -> Dossier`, with terminal requested-resource pinning so sibling births never invalidate unrelated approvals and birth-scoped `Start` capabilities stay anchored to their subject). Actor identity always comes from the admitted session, never from untrusted request input. Point checks start from both ends of a path and read the cheaper side, so a check costs what its path costs, not what the principal can reach. A recursive relation (group in group, folder in folder, manager chains) declares a **maintained reachability closure** (`recursive(index = .., max_depth = .., max_pairs = ..)`): every commit keeps it with sound delete-and-rederive maintenance, falls back to a counted live walk (never a refusal, so revocations always land) while its graph exceeds the declared ceiling, and serves point checks, listings and currentness from closure entries on every branch and historical snapshot. Deep recursion without a closure is refused at declaration, a hot ability can opt in to **full materialization** (each check one stored pair, each listing one range), and each ability's compiled plan is visible in diagnostics and DevTools.
- **Tie in when:** Adding any new query, mutation, branch action, workflow control, or diff view — declare explicit authorization, anchor rooted capabilities to their governing birth subject, and never mint or bypass authority outside admission.
- **v2 branch and data separation:** branch lifecycle abilities (`Enter`, `Commit`, `Fork`, `Protect`, `Merge`, `Approve`, `BreakGlass`) granted on a branch open only operations on that branch; a row's data rights (`Read`, `ReadSensitive`, `Reveal`, `Write`, domain abilities) come from its scope, entity, inheritance and bounded k-hop `PathRule`s with field predicates, and a deny on the branch or from a matching path still withholds them. Every host read needs `Enter`, a write needs `Commit` plus row `Write`, and a merge needs `Merge` plus target-side `Write` on every row and both ends of every edge it writes, and source-side `Read` on every row it carries as the source holds its facts (a bound pick or revert too). A `#[worth(capability = Abilities::Variant)]` field is disclosed only with that domain ability, and `Session::with_purpose` binds reads to purpose-scoped allows; a deny binds every purpose. Proved in Verus (`branch_row_share`, capability field bits, producer policy fold) and Lean (`BranchDataSeparation`, `FieldDisclosureNonInterference`).

### Scoped Disclosure (Non-Interference) & Eligibility Checks
When a user is only allowed to see part of a database (for example, one site or tenant), WORTH enforces strict non-interference: queries, paginated lists, diffs, previews, and counts behave identically regardless of what exists in hidden rows. Apps can also ask the engine whether a principal is eligible for an action and get a human-readable explanation of why or why not.
- **Tie in when:** Adding cursors, counts, conflicts, error messages, or caches — verify that two databases differing only in hidden rows produce byte-identical output for the scoped caller.

### Per-row query disclosure

Declare an installed entity-scoped ability with `query_definition.disclose_rows_by(ability)` on a query with a public field disclosure contract. Its scope paths determine which roots can enter a one-shot query. This covers direct reads, stored root-path reads with flat result shapes, and native managed-index Parent queries with flat Sources. Stored paths check each endpoint of the disclosed kind before following it, including intermediate endpoints of self-relations. Root-path queries order and page the admitted rows.

`Session::query` and pinned `Snapshot::query` use the same declaration. A pinned read requires row authority at the pin and at the current head. `query_result` reports the returned row count and disclosed projection work. Its row-scoped receipt withholds branch basis coordinates and physical work.

A row-disclosed managed-index Parent builds and ranks its Source input from admitted occurrences, including the corpus used by BM25 top-k. Readiness retains that audience's provider material for the selected truth and security bases. WORTH checks the row audience on each read and reuses material when both bases match. The Source's own READ ability governs direct calls to the Source.

### Delegation, Revocation, Mandatory Review & Break-Glass Elevation
Principals can delegate and revoke capabilities, require mandatory peer review for sensitive actions, and request time-bounded break-glass **Emergency Elevation** (with approval and mandatory audit logging) for urgent overrides.
- **Tie in when:** Merging branches or running remote sessions — emergency elevations are strictly branch-local and must never persist onto `main` during a merge or fast-forward.
- **v2 break glass:** `Governance::activate_break_glass(&BreakGlassRequest)` needs `BreakGlass` on the branch, a non-empty reason and a TTL of at most 24 hours; it refuses another branch as target and rights whose effects outlast it (`BreakGlass`, `Protect`, `Approve`, `Fork`), and commits an expiring emergency grant, applying only on the branch it was broken on (no fork copies it, no delegation from it leaves it), and a non-rewindable audit effect (listed by `break_glass_audits()`), and every open snapshot, memo, live aggregate and query watch moves with it and again at expiry with no commit. The authority clock latches its newest reading and each checkpoint carries it across a reopen, so stepping the wall clock back never revives a lapsed grant, and a commit is judged at the instant it seals; a delegated grant is valid only as an attenuation of every ancestor (rights, window, purpose, and a domain `ceiling` no higher than its parent's).

### Shared Access, Remote Sessions & User-Facing Refusals
Multiple principals can share access to a Home (locally or over a remote codec) with scope-limited grants, and every refusal translates into a safe, structured user-facing refusal message without leaking internal debug strings or hidden record details.
- **Tie in when:** Adding new failure modes or remote handlers — bind grants to the specific Home incarnation and provide a clean user-facing refusal summary.

On a program-typed `Home<P>`, `grant_scope_access(..)`, `revoke_scope_access(..)`, and `serve_remote(..)` forward shared-access operations for Directory Homes, including authenticated loopback serving.

### Opaque Authenticated History References
Whenever WORTH returns a handle to a past commit, audit entry, or provenance point, it encodes it as a per-Home HMAC-authenticated opaque token instead of raw commit numbers or branch names. Passing a foreign or undisclosed token returns the exact same "unavailable" error so attackers cannot probe whether hidden history exists.
- **Tie in when:** Returning commit/history IDs in UIs, APIs, or cross-Home imports — never expose raw internal commit integers, and reject tokens belonging to a different Home.

### Portable Query Packages & Certification Replay
Program definitions and schemas can be exported into canonical binary archives and readmitted on another Home with strict integrity and canonical-roster checks. Deterministic execution replay is kept strictly isolated in a separate certification-only crate so production hosts never pull in replay/reconstruction authority.
- **Tie in when:** Adding new schema/declaration constructs — add versioned archive serialization, and keep certification replay out of the production Host dependency graph.

---

## 6. Semantic Git & Database Branching

### Multi-Parent Commit DAG, Named Branches & Immutable Tags
WORTH treats the database itself like Git: you can create named branches, pin immutable tags to exact database frontiers, walk 2-parent merge histories using generation-pruned lowest common ancestors (LCA), and fast-forward along the first parent. Every head move linearizes atomically against an expected revision on durable branch references.
Pin an earlier retained commit on a Memory or Directory Home with `session.snapshot_at_recorded_commit(commit, work)`. A Directory Home also accepts its durable commit coordinate across reopen.
- **Tie in when:** Writing any history walker, retention rule, or historical read — always expect 2-parent merge commits and retain both parents.

### Linearization-Point Branch Protection & Dual-Control Merge Governance
Branches (like `main`) can enforce protection rules — forbidding direct writes, forbidding deletion, requiring merge authority, requiring a bound review packet, or requiring a **distinct approver** (`require_distinct_approver()`, rejecting both the merge proposer and any conflicted-review author/resolver/submitter durably across reopen) — checked atomically inside the verified protection gate at the exact moment a branch head moves or retires. Branch authorization installs cleanly via `with_branch_authorization`, and branch previews, target-side diffs (`preview_merge_with_target_changes`), conflict codes (`ConflictSubject::code()`), and entries serialize directly (never deserialize) for HTTP/UI boundaries.
- **Tie in when:** Adding any operation that moves or deletes a branch — it must go through the branch protection gate bound to the current protection epoch and preserve dual-control author attribution across reopen.

Branch isolation can independently forbid using a branch as a merge or cherry-pick source, merging into it, and using it as the origin of a named branch or environment fork.

### Instant O(1) Copy-on-Write Database Forks & Fail-Closed Sandboxes
You can fork an entire multi-product database instantaneously from a live head, tag, frontier, revision, history token, or point in time. Sandboxed forks boot with hard isolation: inherited external outboxes, inbound webhooks, and recurring jobs are quarantined so experimenting in a fork can never trigger real-world side effects. Non-promotable `DryRunOnly` forks let you test schema upgrades safely before touching production.
- **Tie in when:** Adding any external integration, background worker, or persistent token — check the sandbox posture at startup and namespace tokens by Home incarnation.

`SessionBranches::list_environment_forks(after, limit)` pages active forks in name order under the serving branch's read authority. Entries carry the fork's identity, parent fork when nested, exact base commit, lease expiry, outbound posture, and a scoped fork's admitted effect classes.

### Scoped Live Forks for Preview and Staging Environments
`ForkSpec::scoped_live("preview-42").admit(ReceiptMailEffect::reference())` creates a live fork that sends only the external effect classes it admits; every other class (billing, DNS, webhooks) is held in the fork with `EffectQuarantinedByForkPolicy`. The scope is recorded with the fork and survives a Directory Home reopening. Creating the fork requires the creator to hold the program's `ForkAuthorization::scoped_sending(..)` ability for each admitted class, and every contact asks again in the live Home, so revoking the grant holds every later effect. Each transport request carries `environment()`, the originating fork's incarnation domain, so a preview's effect is never taken for production's. A fork whose sent effects still await their owners' answers refuses `discard(..)` with `UnsettledBranchEffects` naming each effect, and no unsettled effect passes to production's outbox.
- **Tie in when:** Running preview or staging environments against real providers — admit only the classes the environment may reach, route by `environment()` in the transport, and settle sent effects before discarding the preview.

### Caller-Keyed Mutations at an Expected Head

Use `session.run_with_key_at_head(intent, &key, expected)` to commit a fresh keyed mutation only at the supplied branch head. A stale head leaves the key available for a later attempt. Once the key commits, the same intent recovers the original receipt regardless of the supplied head, including after a Directory Home reopens. The serving branch can also recover the receipt across recorded workspace gesture adoptions. Use `snapshot_at_original_receipt` to read the original commit while it remains in retained history. A changed intent returns `IdempotencyIntentDrift`.

Use `session.batch().ordered().at_head(expected).run(key, author)` to apply the same branch-head precondition to a keyed edit envelope. A successful envelope commits its authored stages and required coupled outputs together. A stale fresh key yields the typed `ExpectedHeadMoved` denial and remains available for retry. The same intent recovers the original envelope receipt across recorded workspace gesture adoptions and Directory reopens.

### Personal Workspace Undo & Redo
Use `session.undo()` or `owned_session.undo()` to move a personal workspace backward or forward along its own history without writing a commit. `cursor()` returns an `UndoHeadToken` for compare-and-swap protection. A stale token refuses with `HeadMoved`. `watch()` returns an `UndoWatch` that reports cursor changes so an editor can keep its controls current.

Use `with_step_label(..)` to name the next new commit. Author an atomic batch with `session.batch().ordered().label("Edit Wall")?.run(key, author)`. The author can return an error to discard the draft and preserve the undo cursor and watch. Owned sessions lend the same builder through `try_with_session`. `undo().begin_group(..)` opens a modal group whose adoption creates one undo step. Cancellation discards the group.

Use `session.on_branch(branch)` to edit a live personal named branch. A gesture or modal group advances that branch in place and retains its label and undo boundary across Directory reopen. See [History gestures](docs/history-gesture-groups.md).

Rewind fails closed at committed external effects, unsettled or committed aftermath, open obligations, active groups, and shared or protected branches. Shared and protected history uses an audited revert commit. The workspace reference gate has Verus verification, Lean 4 proofs, Quint models and trace checks, and compile-fail fences for workspace authority and token construction. See [Personal workspace undo and redo](workspaces/worth-query/docs/foundations/workspace-undo.md).

- **Tie in when:** Adding editor commands or gesture flows, use a fresh cursor token and surface any barrier through the platform's typed refusal.

### Policy-First 3-Way Semantic Merge, Cherry-Pick & Compensating Revert
Merging two branches compares only touched records against their common ancestry and applies explicit per-field merge policies (`FailOnConflict`, origin-tracked `MonotonicCounter`, `AdditiveSet` union/tombstoned sets, or custom policies). For criss-cross histories, `merge_bases` lists the real ancestors and merge previews and proposals synthesize a deterministic virtual comparison base. Directed `cherry_pick` applies a single commit's delta, while `revert_commit` writes a fresh compensating commit and tracks undone and reapplied merges.
- **Tie in when:** Adding any new mergeable field type or primary-graph record kind — register an explicit kind owner and merge policy (unclassified kinds fail closed by design).

### Durable Merge Sessions, Review Packets & Fork Promotion
Use `propose_merge` to open a durable `MergeSession` and inspect each conflict with `next_unresolved`. Resolve `MergeConflict::Value` with `resolve_field`, `MergeConflict::Relation` with `resolve_relation`, and `MergeConflict::Lifecycle` with `resolve_lifecycle`. Relation choices select a branch's edge or replace a contested payload. Lifecycle choices accept deletion, restore the modified record, or restore it with its owned ancestors. Persistent Naming conflicts keep their precedence and use `resolve_naming`.

`seal()` and `approve_merge()` validate the resolved graph against all ten Graph Integrity Laws, including acyclicity and ownership, and check owned cascades and installed commit invariants. A refusal leaves the target head unchanged. `ReviewPacket` v3 binds every recorded choice, the pinned heads, the reviewed delta, and the settled candidate head when present in its SHA-256 digest. Approve with the reviewed digest while the heads are current. Memory and Directory Homes enforce distinct-approver policy alike. Directory Homes preserve the choices and resolver attribution across a cold reopen through `resume_review`.

Call `materialize_review(review)` after submitting a proposal to settle its derived outputs on a Home-owned candidate branch. Inspect it through the ordinary branch read APIs, then fetch the packet and approve its digest. Approval advances the target to the inspected commit, and approval or cancellation retires the candidate. Directory Homes preserve live candidates on reopen. Portable review archives carry the authored draft and can be materialized after import.

Use `promote_from_fork` to land approved changes from a separate fork Home. Use `recover_promotion` to retrieve the outcome even after the fork is discarded.
- **Tie in when:** Changing protected-branch governance or conflict shapes — ensure review digests bind every decision and promotions re-admit all deltas under live authorization.

### Scoped Diff/Merge, Authorization Impact & Branch Custody Guards
S8 scoped disclosure limits diff and merge previews to admitted fields, relations whose endpoints are both disclosed, and conflicts whose subjects are disclosed. Changes outside that scope leave the scoped result unchanged. Merges within a caller's ReBAC reach succeed without global admin rights, report any permission changes via `authorization_impact()`, fail closed if grants went stale mid-review, block branch-local emergency elevations from landing on `main`, and guard open query obligations, unsettled outbound dispatches, and mismatched schema versions across both merges and fast-forwards.
- **Tie in when:** Adding new authorization rules, durable obligations, or branch operations — emit mandatory audit and watch events and register fail-closed custody on both merge and fast-forward.

### Persistent Naming Merge (Lineage Combination)
When two branches independently create, amend, split, or retire persistently named entities, relations, or groups, WORTH combines their canonical lineage graphs rather than matching raw field values — giving split-vs-amend naming conflicts precedence over raw modify/delete, deduplicating pick-then-merge births, checking ReBAC reach across displaced subtrees, and preserving exact replay after disk reopen.
- **Tie in when:** Adding new naming transitions or group types — route them through lineage reconciliation and verify index-loss reopen parity.

### Causal Derived-Output Recompute & Impact Preview
Instead of field-merging derived outputs (like CAD geometry or computed risk scores), WORTH merges authored inputs algebraically and then causally recomputes only the affected derived outputs and conditional arms (retiring inactive arms) for producers with a pure fresh-evaluation contract — failing closed on history-dependent producers. `preview_merge_impact` explains which downstream queries and invariants would change if a branch merges, governed by scoped disclosure and ReBAC.

Coupled settlement and standalone fresh output publication can atomically
replace declared producer-owned link sets while preserving keyed output identities.

Authored changes and settlement-coupled derived outputs publish atomically in one composite commit on all six settlement paths. These are `merge_reviewed` (through `merge`), `approve_merge`, `cherry_pick`, `revert_commit`, `reapply_undone` (through `reapply_undone_merge`), and `promote_from_fork`. A coupled producer refusal leaves the branch head unchanged, and recovery can finish an interrupted publication once. Remaining uncoupled outputs can be recomputed separately. Lean 4 proofs and Quint models cover the atomic publication contract, with Memory and Directory conformance traces. See [Atomic derived settlement](docs/capability-index.md#atomic-derived-settlement).

A family with an ordinary identity-reconciling producer can install a separate `merge_only` fresh producer for atomic settlement. The fresh operation computes from merged authored inputs. Set
`settled_upstream_families = &[Family::IDENTITY]` to read a strict prerequisite
through `DecisionReader::current_output`. Query admits the exact members of
the prerequisite publication after it settles in the wave or is verified
clean against the staged merge. This also supports chains between distinct
instances of one family.

### Structural Ownership & Incremental Footprints Across Merges
Ensures 2-parent merges, restores, and cherry-picks never orphan owned children or silently cascade-delete unreviewed subtrees, updates maintained spatial/prefix/predicate indexes and governed watches incrementally without full rebuilds, and supports cold-residency historical reads across 2-parent merge commits.
- **Tie in when:** Adding new index domains or structural parent-child relations — consume merge footprint deltas and defer watch wakes until after merge locks release.

### Portable Offline Review Archives, Lifecycle Hooks & Deep Platform Tie-Ins
Exports and imports verifiable offline review-packet, branch-delta, and binary-payload archives across air-gapped Homes that share an authenticated common frontier (rejecting unrelated histories or tampered bundles fail-closed), carries the authored changes of picks and reverts, isolates occurrence-bound caches across branches, wires merge-session and fork leases into close custody, and closes cross-engine merge seams (LCA frontier-pin protection against reclamation, aftermath recovery custody, relation-owned edge payloads, change streams and async writebacks across 2-parent merges, active gesture guards, and maintained Orbit/`ComponentSet`/Summary parity).
- **Tie in when:** Adding any cross-Home transfer or engine-level sidecar — verify 2-parent merge, fork-discard, and offline archive parity from day one.

---

## Retired APIs & Current Limits

- **Retired & deleted (never revive):** Hand-authored inverse undo (`WorthQueryCorrection`, linear `home.undo`/`redo`), legacy in-place document/model history (`HistoryDocument`, `OwnedModelGraph`), legacy separate workflow Home (`WorthQueryWorkflowApplicationHome`), legacy `worth_query_recurring_rule!`, legacy derived-state Signal/Bridge branch merge, legacy Relational merge (`LastWriterWins`, `Debug` digests), and authority-minting `*_for_test` constructors.
- **Planned / not built yet:** Multi-hop correlated joins and bulk provider set execution, governed decision attachments and incremental summaries, full cross-attempt subartifact reuse (beyond branch occurrence safety), runtime lifecycle consolidation, Store background auto-compaction / replication / point-in-time recovery, in-place Memory Home program upgrades, and migrations that add conditional declarations to a Directory Home.
