# WORTH v2 architecture

This document is for reviewers and new engineers. It covers what WORTH v2 is
made of, how the pieces depend on each other, how the front door fails
closed, and how correctness is checked. To build an application, read
[Build an application](build-an-application.md). For contributor rules, read
[AGENTS.md](../AGENTS.md). [Primitives](primitives.md) names the one owner of
every walk, disclosure probe, id, ref move, merge law, budget and codec.

## 0. The design in one paragraph

Applications usually spread their rules over separate systems: a database, a
permission service, a cache, a pub/sub layer, a job queue, an audit log, and
custom code for undo and merge. Each gap between those systems is a place
where a rule gets forgotten. WORTH puts all of them in one engine instead:

- one persistent copy-on-write tree (`worth-ptree`) holds every row, index,
  grant, schedule, effect record and derived output;
- one commit fence (`worth-relational`) moves every branch head;
- one disclosure authority (`worth-authz`) decides what each reader sees;
- one reactive graph (`worth-signal`) keeps derived state current;
- one declarative program (`program!`) states every rule.

Because the substrate is shared, each new primitive gets the guarantees of
the others for free. Branching, undo, merge, live delivery and disclosure
work the same way for every table, including the engine's own system rows.

## 1. The ten primitives

| # | Primitive | Owner | What it covers |
|---:|---|---|---|
| 1 | **One root, one CoW tree** | `worth-ptree`, `worth-store` | One parameterized B+tree, `PTree<K, V, S>`, with a monoidal summary `S`. It is used for tables, ordered/spatial/BM25 indexes, postings and inverse predicates. Cloning takes `O(1)` time, and the length and summary are also `O(1)`. `PTree::diff` walks two trees together and skips every subtree they share (the same resident node or store handle), so two roots `k` entries apart diff in `O(k log N)`; undo/redo, merges, change streams, memo footprints and folds all diff this way. Nodes are `Resident` (built by an edit) or `Cold` (a `NodeStore` handle), so a home can be larger than RAM, and one checkpoint covers everything. |
| 2 | **Refs** | `worth-relational` | Branches are named pointers moved by one compare-and-swap. The same mechanism gives tags, gestures, undo/redo lines, bookmarks, review branches and environment forks. Each ref carries a `DurabilityPolicy` (`MemoryOnly` or `PowerLossDurable`) and a `BranchProtection`. A bookmark's branch is pinned when it is forked, and the one ref transition refuses every later move of it. |
| 3 | **Rows in three scopes** | `worth-relational`, `worth-query-decl` | `RowScope::Branch` rows fork and rewind with undo. `Home` rows (principals, grants, the effect ledger, global records) never rewind. `Volatile` rows (presence, cursors) last only for the process. All three share one row space, so all three get logging, disclosure, watches and indexes. Every branch aspect of an entity lives in one `EntityBundle` entry (structure-of-arrays, keyed at the presence row, with per-aspect stamps), so an entity costs one tree entry plus its placement; signal reads stay per aspect, each aspect its own graph key inside the bundle entry, with no cap on how many a schema declares. |
| 4 | **Constraints** | `worth-relational`, `worth-query-decl` | Pure validators run against the candidate root. They cover graph laws (cardinality, acyclicity, `no_self_edge`, uniqueness, block/cascade delete, `min_reachability`), partition isolation (an isolated aspect's entity references stay in its row's scope), `one_of` aspect groups, owned-row cascade, scoped `WorthInvariant`s (which may read along declared paths of one to four relations) and write authorization. |
| 5 | **Derived nodes** | `worth-signal` | Each branch head's derived outputs form one reactive graph over that head's row tree, backed across fresh, post-checkpoint, and post-undo heads by one unified paged `BranchDerived` (`PartsTree` + `worth-ptree`-backed `PagedEdgeStore` implementing `worth_signal::EdgeStore`). Every commit walks the exact same `extend_cone_with_store` forward cone over paged reverse row, range, region, and producer-owner trees without loading the entire graph into RAM (`proofs/lean/WorthSignal/WorthSignal.lean`, `proofs/lean/RelationalSignal/PostCheckpointEquivalence.lean`). A computation depends on the nodes, rows, key ranges and index regions it read. A region is recorded even when the probe found nothing, and the commit that moves a row into or out of it marks its readers. `worth-signal` indexes regions through the caller's `RegionLaw` and knows nothing of boxes, keys or tables. Fresh producers, memoized readings (`MemoFootprint`), live queries and folds settle glitch-free with early cutoff. At open, relational resolves declared observations to their suppliers and condenses the graph into groups. Ranked recursion must descend strictly on every cycle. Formula recursion is checked on the candidate. At settlement, a group's transitive predecessors must be closed, including final withdrawals, index projections and name handoffs. Independent groups share one ordered wave. A ranked group uses its footprint DAG to select the ready roots. The Home declaration digest binds the inputs, excluding inferred levels. Every ranked producer must inherit a root projection, register a stage projection from an earlier output on that root, or declare `footprint = global("reason")` to serialize its partition. A child uses its ranked parent as the root. Missing bindings prevent opening the home with `Error::Schema { producer, root }`. `FootprintWire` persists the declaration binding even with empty layers, avoiding directory scans across checkpoint and reopen. Live dispatch indexes open key ranges and spatial windows with the same region law. It asks which predicates either disclosed image touches, including unchanged keys on a display edit. Authority changes wake independently. Async nodes are part of the same graph. `why_changed` explains any value. Each producer produces its output's row key, so a reader of an output reads its producer: chains of outputs of any depth settle in one pass, and a cycle through outputs refuses the commit. A cluster scan of one aspect reads only that aspect's producers, so a rollup may sit in the cluster it sums. An output is disclosed with its subject row, so its producer reads only rows every audience of that row sees: the row itself and its co-disclosure class (`SchemaBuilder::disclosed_with`), the owner row and the child rows pointing at it through one inherited, same-scope, same-cluster relation. A path or pair producer (`produce_paths`, `produce_pairs`) settles rows of several owners instead using dynamic keyed child nodes: the parent join or path-root node publishes keyed `(key -> payload)` child membership, and each `(left, right)` pair (`Decide` + optional `Detail` sub-child) or path step runs as its own independent tracked node in `worth-signal` with native early cutoff and zero sibling replay (`pair_evaluations == 1`, `replayed_sibling_reads == 0`). Each such row names its witnesses, the authored rows it was computed from, and is disclosed to whoever sees all of them, so its callback reads only rows whose witnesses are among those. The engine alone finds which rows meet: a join records its region across every owner, and no callback, reader or error learns of a partner it may not see. A required producer can separately read an explicitly released public projection through a declared single-target link, tracking the edge range and target field. A keyed projection selects one authored child of that linked owner in the subject’s scope, tracking its exact ownership edge even on a miss and only its released field on a hit. An ordinary read of a live row outside the subject's class stops settlement with `OutsideClass`. A missing row remains absent, and scoped name resolution returns no match for a name outside its authorized scope. A cluster scan reads only a classed subject's own cluster, which commits keep to one owner's rows. The front door declares the class with `#[worth(disclosed_with = Owner)]` and places rows through the one placement door (`Tx::create_owner`, `Tx::create_child`, `Tx::insert_child`): an owner in a cluster of its own, a child in its owner's. Unique key digests and the aspects a composite index reads (joined texts, an interval's bounds, a box's grid corners) are outputs of this graph too, spine-owned projections of their row's fields. Derived fields (`#[worth(derived = "...")]`) and `FormulaField`s are outputs of this graph: a worth-expr formula admitted against the row's class, reading exactly the field aspects it names. A memoized reading is a node keyed by its recipe and disclosure posture. A commit marks the readings whose recorded reads it crosses. A clean span serves the reading without comparing those observations again. Forking the head forks the paged graph in `O(1)` time. |
| 6 | **Time as an input** | `worth-signal`, `worth-relational`, `worth-home` | Time enters the engine as data. There are six combinators (`After`, `AtOrAfter`, `Debounce`, `Throttle`, `StaleAfter`, `Interval`) and a durable fire frontier for schedules, all driven by an injected `Clock`. The core uses no OS timer. |
| 7 | **Effects** | `worth-relational`, `worth-home`, `worth-query-host` | External effects are home rows with a state machine: `Pending` → `InFlight` → `Accepted` / `Completed` / `Uncertain` / `Failed`. `Home` reserves due sends and probes durably and invokes `EffectDriver` outside the writer lock. Uncertainty stays held until provider confirmation or proof that every issued attempt was closed without execution. |
| 8 | **Read lens** | `worth-relational` + `worth-authz` | A `ReadView` is the only way rows leave the spine. It is one pinned root projected for one audience. The S8 disclosure rules apply per row and per field: secrets are redacted, a revocation is fenced at head time, and every filter, ordering, page and aggregate runs after disclosure. `diff_from(&earlier)` diffs two views of one principal, across branches too, disclosing each side through its own view and its own placement of each row; `disclosure_basis()` names the authority a view discloses under with its branch unnamed, so a consumer can tell when rows two branches hold alike are disclosed alike. Stored values decode only through `decode_admitted` under a `DecodeBudget` (bytes, nesting depth, variable-length collection items, with a sticky first-failure latch), invariants included; `ColumnWriter` refuses a value past the stored depth or items as it writes it. |
| 9 | **One commit pipeline** | `worth-relational` | Every change is a typed root delta, validated against the current root under one writer fence. This covers ordinary writes, three-way `merge_branch`, `cherry_pick`, `revert_commit`, gesture adoption and program transitions. |
| 10 | **Commit journal + cursor** | `worth-store`, `worth-relational` | One WAL with `(RecoveryEpoch, CommitSeq)` stamps and a bounded change window. It feeds live queries, exact change streams (a lagging stream resets), `on_dirty` wakes (which stay silent on edits the reader cannot see) and crash recovery. Each page frame carries a security header (key scope and version, tenant scope, authenticity class; plaintext and local today) and every digest is domain-tagged. |

### Reference cohorts

A producer’s `targets(T)` declaration requests the identity of a row
from the required fresh writer of `T`. Assembly groups mutually reachable
writers. Within a group, no callback may depend on a peer’s value, linked
input or subject creation. The resulting value graph must be acyclic.
Identity requests add no value dependency to the inferred plan. A writer
may run before its target, but its rows stay private until binding.

Settlement collects complete sets as their groups close. A
pending target keeps its requester frozen while its writer can still
run. The boundary compares arriving slots with recorded reads of scoped
unique claims, releases departures, assigns holders and settles name
plans. Each private digest covers the disclosure owner, table, key
fingerprint and framed key. A hit must also match the full ownership
record. Rebuilding unique claims therefore rebuilds the key directory.
The signal value stores the request, so changing a target’s payload alone
does not invalidate a requester.

Only the closed batch reaches downstream readers. The field and native
edge diff share the transaction’s publication fence. When multiple
writers fail, the first diagnostic in table, subject, output and field
order that the caller can observe on both heads wins. An entirely hidden
failure gives the ordinary read denial. Probing an address polls for
cancellation without debiting the caller for private work.

A key belongs to its disclosure owner. A sibling subject can retain the
holder’s slot and generation across ranks when the holder is unreserved and
either unnamed or continuing its name. A split must repeat the same writer,
parent key and typed side. A minted merge records the key of each parent in
persistent name order, so the same writer can restate the exact set after
the parents retire. The transferred row moves in its own wave, so later
ranks never see it leave. Settlement remembers it and judges its lineage
once the pool has no writer left to run. If any subject in the pool has
released a parent under one of those keys by then, the plan consumes that
life and only the rows that name it move to fresh holders. A parent that
came back was not released, whether to its own subject, to a sibling or as a
renewable birth that still waits for the close. A name whose row was omitted
retires only in the pool’s final close. If a reader of that name then
releases a declared parent, the transaction refuses, as no round is left to
rewrite the rows.

After the last name wake and claim movement, settlement
compares the opening and final placements, owners, keys and lives. It
opens the native incidence ranges of departing holders. The same rule
covers a deleted authored endpoint. A clean posting that still requests
a withdrawn lot refuses the transaction with `BrokenReference` and
`Withdrawn`, even when a renewable name keeps the lot ID alive. The
posting callback stays asleep. Its writer may explicitly replace or
withdraw the request in the same transaction.

Preview and landing settle the same merged candidate. An existing
request can come from either opening head. Concurrent fresh holders of
one address use the target ID after the import checks both bases and
the inverse mapping. Authored fields and their edges follow that mapping.
A computed failure refuses settlement. Only a competing authored field
opens a choice, and changing its origin or life reopens the question.

### WAL receipts and recovery

Replay applies each delta to its actual parent and checks departures
against both images. It also resolves changed producer roles from the
persisted complete sets and compares the resulting fields, adjacency and
key associations with the stored rows. Checkpoints retain these requests
and the ownership records needed by the next delta. No producer callback
is needed to verify a replayed binding.

Signed merge uses the existing branch lanes and one transaction delta.
The target publication, approval account, action rows, attachment claims,
nonce spends, review cleanup and requested ref operations share one WAL
position. A pending keyed row carries the admitted digest, publisher binding
and action identity. Staging checks the action spend and both parents and binds the graph node ID.
Replay and checkpoint validate the stored binding without executing the action or producers.

The current receipt format distinguishes ordinary outcomes (0), installed
signed merges (1) and pending logged merges (2). Checkpoint decoding rejects
pending receipts. The commit account format advances to version 3. Recovery
selects an intact prefix. A confirmed receipt keeps naming the historical
commit even when another publication later moves the target or tag.

Single-branch durable transactions seal concurrently. An idle Home writer
starts immediately. While it is busy, up to 256 sealed actions can queue
without holding branch lanes. The oldest waiter takes the next group and
acquires its lanes in order. Consecutive single-subject lease actions sort
stably by subject. A group stops at 256 changes or 256 KiB of encoded
records, keeping a larger individual transaction intact.

Each action passes the existing commit fence against the preceding accepted
root. Refused actions consume no LSN. The store assigns the accepted frames
consecutive LSNs under one WAL lock. The Home releases its writer before
syncing through the last frame. Only the durable receipt releases those
roots to readers, with live changes evaluated at each intermediate head.
A failed flush leaves the published head intact and poisons the writer.
Recovery may find complete unacknowledged frames, including after a lost
manifest reply. A group shares the cost of durability, while each action
remains an independent recovery unit.

The cut owns each answer until publication. A writer-dependent refusal
or unchanged answer waits for its predecessor. If that predecessor cannot
be confirmed, the caller gets `DecisionUnavailable` without the private
reason. A read based only on an already published snapshot keeps its
answer. A rejected reservation takes no LSN. An uncertain append or
flush is indeterminate, expressed as `OutcomeUnknown` by Result-only
operations. A changed receipt carries its own epoch and LSN. An unchanged
receipt has the zero stamp.

The Home keeps the Store writer private. Closed fork, deletion and record
operations update branch labels, history, bookmarks and job checkpoints
under the writer. Readers use a published snapshot. Independent memory-only
branch updates can appear while a strict sync is pending. Only confirmed
coverage releases strict records and provider reservations.

One device handle holds the filesystem or RAM writer lock. Each open also
requires that handle's exclusive `WriterLease`, returned by `Media::lock`
and forwarded by wrappers. The fused media owns it through admission and
until the last store, page or blob handle drops. Keeping a raw media
`Arc` allows later reuse without admitting two simultaneous writers.

Store records a separate little-endian `u64` durable end immediately after
the recovery cut in the CRC32C-protected manifest. The `WRSTMAN3` format
requires a role tag after the root list. Store refuses earlier manifests,
including `WRSTMAN2`, before any repair or write. A fresh standalone home
starts at zero and a seeded home starts at its seed LSN. The standalone
recovery cut names the last open's accepted prefix.

The Store voter kernel has a separate open on the same media abstraction.
Provisioning requires empty media and a common genesis with three sorted
member keys. A manifest binds one member, its term and vote, the committed
prefix, the installed image, any pending trim and the archive hold. Boot
starts the voter as a follower. Recovery syncs and records the complete
private suffix in the durable end before any replay can acknowledge it.
The committed point still advances only through the consensus protocol.
Cluster WAL kind 2 binds configuration and term into the audit chain.
Only a durable match from a second member for a current-term proposal
advances the leader's commit. Each new term begins with an incarnation
barrier. An independent request and matching reply fence each read. This
kernel has no application or network entry point yet.

A voter persists its term before accepting frames. A replacement first
records the matching prefix as a trim intent. Reopening completes the cut,
syncs the segment names and clears the intent before appending. A snapshot
carries a committed coordinate, an authority floor and a content-addressed
image. Its caller supplies a complete application image and stages it on
the recipient. Installation preserves the local vote and term. When an
archive hold is active, the archive owner must verify the external prefix
again after a restart or leadership change before compaction can proceed.
The voter checks that observation against the local committed log.

A WAL leader syncs a cohort and releases its turn. Before issuing any
durable proof, including a barrier promotion or pending upgrade, Store
takes the manifest lock, then briefly locks the WAL to sample the contiguous
synced end, including cohorts synced while it waited. It releases the WAL
lock before reusing existing coverage or atomically replacing the
current manifest and flushes its directory. This adds a staged file sync
and namespace flush per publication. Failure fuses the open. Checkpoints
serialize separately. They release the manifest lock during WAL sealing,
page flush and cleanup. Publication retains both the sealed end and the
latest receipt floor. Only the checkpoint cut permits retirement.

Recovery verifies a gap-free sequence from the checkpoint through the
greatest of checkpoint, recovery cut and durable end before changing bytes.
A clean image writes nothing on open. Every scanned record must already lie
within the published durable end, with no torn tail, stale file or
unpublished index, and the only repairs owed must be syncs of an unsealed
WAL tip or of an adopted blob segment and its directory. The image must
also hold a root or a record; creation stays eager. Such an image may be a
checkpoint with an empty WAL, or WAL records the manifest already covers.
The store
then reports, without publishing, the epoch its first write will reserve
(`Store::epoch_reserved` is false). `Home::open`, previews and pure reads
leave every file byte-identical, and `OpenReport` shows `writer_active`
false with the epoch and incarnation that first write will take.

The first real mutation activates the writer: a commit or act with a
non-empty delta, a staging lease, a backup, a checkpoint, blob
reclamation, or a close after a read advanced the authority clock.
Refusals and empty actions discard their private prefix without WAL I/O.
`manifest/reserve.rs::OpenManifest::reserve` applies the owed syncs, then
publishes the epoch and cut by one atomic replacement.
`worth-home` `Batch::new` places the incarnation frame ahead of the first
action, so both share one assignment and one full sync. Recovery can see
the incarnation alone if the action's frame tore. A reservation that fails,
or a panic inside it, fuses the store, so no later write can issue the
unpublished epoch. A blob tip its index file covers needs no directory sync,
because an index is written only after the roll's durable replacement.
A process that exits between renaming a segment and indexing it leaves an
unindexed tip, which the reservation syncs before admitting appends.

Recovery of any other image syncs the accepted prefix and retained WAL
directory entries, then publishes its cut and floor together with a new
epoch before repairing any torn suffix. A crash can interrupt this
sequence again. Loss of protected bytes is corruption and prevents open.
The guarantee assumes surviving media that honor sync and atomic replace.
It does not authenticate history or certify unread lazy pages.

## 2. The Cargo DAG

`tools/v2_guard.py` pins the dependency edges and the token rules on
every PR. The 25 core packages appear in guard order. Each arrow lists direct
dependencies.

```text
 1 worth-id          ← (none)
 2 worth-value       ← id
 3 worth-expr        ← id, value
 4 worth-ptree       ← id, value
 5 worth-exec        ← (none)
 6 worth-merge       ← id
 7 worth-signal      ← id, ptree, exec
 8 worth-store       ← id
 9 worth-authz       ← id, value, ptree
10 worth-schema      ← id, value, ptree, authz
11 worth-relational  ← id, value, ptree, exec, merge, signal, store, authz, schema
12 worth-home        ← id, value, ptree, exec, merge, signal, store, authz, relational
13 worth-macros      ← id                      (the only proc-macro crate)
14 worth-query-decl  ← id, value, expr, authz, macros
15 worth-query-settle ← id, value, exec, authz, relational, decl
16 worth-query-runtime ← id, value, decl, settle, relational, home, signal, store, exec, authz, merge (internal, allowlisted)
17 worth-query-host   ← id, value, decl, settle, runtime, relational, home, signal, store, exec, authz, merge
18 worth-query-open   ← id, value, decl, settle, runtime, host, relational, home, store, exec, authz
19 worth-query-ops    ← id, value, decl, settle, runtime, host, relational, home, signal, store, exec, authz
20 worth-http         ← id, signal, decl, host
21 worth-net          ← decl, http, host, ops
22 worth-devtools     ← signal, decl, host, open, ops, store
23 worth-sso          ← id, signal, value, decl, host, open, ops, http, net
24 worth-jobs         ← id, value, decl, host, open, ops, http, sso
25 worth              ← decl, host, open, ops, http, devtools, sso, jobs
packages/*                  ← worth
courts/*                    ← tier-2 test crates; no core package may depend on one
```

`worth-schema` owns declarations, their validation and the invariant set
digest. Spatial predicates use `worth-ptree`'s `Aabb`. This crate has no
dependency on storage, signals, execution or the expression evaluator.

`worth-relational` installs declarations in `Schema` and owns rows, `Tx`,
`ReadView` and the commit fence. Producer reads stay beside the producer
callbacks in `schema/producer_reads`. Extractors can read pages and changed-row
checks can read the draft. The engine translates declaration errors into
its existing variants and re-exports the declaration types its callers use.

`worth-home` owns the running Home, its writer queue, publication, recovery,
subscriptions, effect dispatch and schedules. It re-exports the engine's
`Error`. Only `Home::commit_with` can submit a transaction for sealing, and
only `Submission::decide` can request admission on the preceding root.
Applications continue to use the declaration and host facades.

`worth-jobs` hosts jobs and webhooks on a Home through those facades
alone. Job identity includes the issuing branch. Its signed lease binds
that branch, the effect, generation and recovery epoch. Worker issue and
completion check the live ledger row, branch access and origin
existence in the committing transaction. Undo cancels only dispatches of
the withdrawn commits. Direct admission writes the result
and job record together. A staged job writes its result at its intake's
fork head, then rechecks those fences and records the intake through
home governance without advancing the target. Webhooks still use their
ingress action on `MAIN`. Only a governed merge can publish an intake on
its recorded target. The Quint model in
`proofs/quint/jobs/external_admission.qnt` checks quarantine and quorum
for a single target. Rust integration tests check target selection.

Each heartbeat reads the same claim generation and authority in the
transaction replacing the job deadline and progress. Only a timely
answer to the current probe that confirms a live lease defers the next
question without spending the unanswered-probe budget. The retry cap and
the observed lease expiry bound that deferral. A cancellation request
closes admission immediately and leaves a running worker its existing
deadline to acknowledge. The next expired probe settles cancellation.

Binary results use the session upload plane. A worker receives a handle
resolved only against the current attempt's bounded set of custody
tickets. The admission transaction checks its attachments against that
set and releases unused tickets. Fencing, cancellation and refusal retire
unspent tickets with the job record. Storage collection reclaims unreachable
chunks. Interrupted uploads that never registered still have the ordinary
custody deadline. Recovery advances the epoch, so a reopened host cannot
accept an old worker's signed lease.

Packed jobs use the same upload and admission paths. The signed lease
bounds logical bytes per part and in aggregate, and the job record
reserves both logical and wire budgets across concurrent uploads.
Packed v1 starts with `WFP` and byte 1, followed by a little-endian
`u32` count (1–256). Each sorted directory entry contains a little-endian
`u64` key, payload-relative offset and length, then the 32-byte SHA-256
digest. Payloads follow contiguously in directory order. The host
materializes each as an independent custody ticket and registers the
group as one attempt handle. The pack itself has no durable copy.

`FamilyAnswer::layout` derives the expected coordinates and inline metadata
from the question the answer row asked. Local and remote `complete_with` admission binds
the result and the handle list to one replay digest. The admission draft
sorts the union by key, checks exact promised coverage, validates typed
payloads and binds the tickets to `part_of` keyed rows beneath the answer. The answer row carries
the directory and a commitment over the count and every key, blob digest
and logical length. The v1 limit of 340 members keeps this directory under
the inline spill threshold. An incomplete draft cannot finish the job.
The same WAL transaction and retained branch roots govern the whole
family, including on an intake. A missing or damaged required attachment
refuses reliance. The parts stand with their answer. Release after it retires
clears payload references without erasing their identities. A pin projects
the directory and standing, then checks owner-relative membership and
disclosure before opening one blob. Metadata ranges open none. The same
live and pinned roots retain attachments across collection and compaction.
Backup and archive replay use the ordinary attachment references.

Remote capability plugins enter a home through `PluginHost` alone. A
`PluginManifest` names the plugin's id, hybrid key, one purpose, its least
grants, the effect lanes it serves, the webhook providers it owns and where
its results land; it exists only validated, and its canonical bytes are
what a publisher signs (`sign_pq`, `verify_pq`). No manifest may hold a
right that administers a branch, nor a branch's right on a scope or
entity, and a staged one none to commit or write on `MAIN`.
`PluginHost::install` claims the id with a home record, enrolls the
plugin's workload in the identity home under a name digesting the home's
whole id, plugin id and generation (`enroll_workload` answers the same
registration again and refuses one made otherwise or revoked), then in
one governance commit activates its principal with its grants. Each entry
becomes two grants: the rights that only disclose (`Enter`, `Read`,
`ReadSensitive` and `Reveal`) bound to the plugin's purpose, and every
other right bound to none. Acting for any other purpose, the plugin's
principal cannot enter its branches or read its rows. An install a
suspension overtook retires the workload it enrolled.

A transaction carries its caller's whole `Audience`, purpose included, so
every read an action makes and every gate it meets judges the purpose the
session acts for. An allow bound to a purpose opens what its holder may
see for that purpose and never a right to change anything: no purpose
lets a caller write, and a worker whose reads are bound to its job's
purpose is leased, gated and admitted with an unbound `Write`. A deny
binds every purpose.

A keyed record is readable by every session holding `Read` on its branch,
or, declared `access = "owned"`, by its owner alone. No session reads an
owned record, whatever rights it holds (`Error::AccessDenied`), and
`Draft::record` compiles only in an action whose `reads(..)` or
`writes(..)` names it. `JobRun`, `WebhookInbox`, `ExternalCursor`,
`WebhookReply` and `PluginRecord` are owned: one plugin never reads the
jobs, deliveries or replies of another. Governance, the home owner's own
authority, reads them.

`PluginHost::suspend` severs every plane of one plugin in
one call: its principal deactivated and its grants revoked in one commit,
its workload revoked, so its leased results, new jobs and webhooks land
nothing; the home's effect posture and every other plugin are untouched.
Both converge when called again after a crash between the homes, and no
registry lives outside the home. The manifest's positive version and sorted
typed sections are signed with its grants. Installation pins a publisher
distinct from the workload. A higher version signed by that publisher
can replace an active generation. A suspended generation requires a
publisher signature over its workload, suspension sequence and manifest
digest. Either transition provisions a new principal and workload, so
the job's signed agent continues to fence old attempts after recovery.
Governance appends the signed declaration and standing to the plugin's
history whenever it changes the current record. `PluginHost::serve_jobs` leases a lane's
jobs only to the plugin's own principal: a job of that lane dispatched for
another agent ends refused. A `PluginSession` reads and acts as the
plugin for its purpose and hands out no governance, home storage or raw
home. `worth-devtools::check_admission_plugin` certifies a plugin: the
seven provider checks on its driver, then that no zombie lease, revoked
delegation, out-of-order event or environment fork lands its work and that
it reads nothing outside its purpose. `check_workload_admission_plugin`
certifies a staged plugin that only runs jobs as a workload principal: the
checks that need an effect driver, a webhook or a delegation are reported
as not applicable, and an expired lease and a cancelled job are checked
too. `proofs/lean/AdmissionSoundness`
proves the four laws those checks test: plugin view non-interference
(`PluginS8`), sequence-guarded ingress (`MonotonicIngress`), staging
quarantine (`StagingQuarantine`) and fenced admission
(`FencedAdmission`), each over whole traces where a trace matters;
`mutants.py` kills each guard's removal, and the worth-jobs
`formal_vectors` suite replays each model's conformance vector against
production.

Current sizes (`python3 -B tools/v2_guard.py --blast-radius --table`):

| Package | Prod LOC | Blast LOC |
|---|---:|---:|
| `worth-id` | 1,462 | 294,501 |
| `worth-value` | 6,258 | 255,739 |
| `worth-expr` | 12,461 | 111,637 |
| `worth-ptree` | 4,024 | 237,020 |
| `worth-exec` | 3,415 | 205,704 |
| `worth-merge` | 3,680 | 193,039 |
| `worth-signal` | 12,930 | 202,289 |
| `worth-store` | 27,234 | 216,593 |
| `worth-authz` | 10,422 | 220,066 |
| `worth-schema` | 2,562 | 191,921 |
| `worth-relational` | 84,230 | 189,359 |
| `worth-home` | 23,676 | 96,363 |
| `worth-macros` | 6,386 | 105,562 |
| `worth-query-decl` | 17,723 | 99,176 |
| `worth-query-settle` | 8,766 | 81,453 |
| `worth-query-host` | 36,929 | 72,687 |
| `worth-http` | 8,182 | 30,491 |
| `worth-net` | 3,321 | 22,309 |
| `worth-devtools` | 5,267 | 5,267 |
| `worth-sso` | 10,220 | 18,988 |
| `worth-jobs` | 8,768 | 8,768 |
| **total** | **297,916** | |

"Blast LOC" is the code an edit can force to rebuild: the package's own LOC
plus that of everything that depends on it, transitively. This is why the
leaves stay small:

- `worth-id` sits under nineteen packages, so it holds only opaque handles,
  fences and the registries every package shares: derivation domains
  (`Domain`), reserved system tables (`SystemTable`) and refusal specs
  (`ErrorSpec`).
- `worth-exec` and `worth-merge` hold pure kernels with no I/O.
- `worth-expr` depends on nothing but `worth-value` and `worth-id` (for the
  one domain-separated derivation), and only the declaration facade imports
  it.

`worth-query-settle` owns producer and rule bindings, governed schema lowering
and the read fence shared by producer callbacks and host reads. Only
`worth-query-host` exposes the producer API to applications. A focused
settlement build excludes Home, the host and all edge crates. Store, merge
and signal enter through the relational spine. Editing settlement can still
rebuild the host when building a host consumer.

Rules the guard enforces across the core:

- **Determinism (packages 1–16):** no `serde` and no `serde_json`. There are
  no hash collections in any package. `SystemTime::now`, `Instant::now` and
  `thread::sleep` may appear only inside the one OS clock adapter. Global
  mutable statics are banned.
- **No dynamic escape hatches:** `dyn Any` is banned. The only seams an
  environment implements are named and listed (`Media`, `NodeStore`, `Index`,
  `Producer`, `FactReader`, `ReadView`, `EffectDriver`, `KeyProvider`,
  `Clock`, `FreshAuthenticator`, `HttpAuthenticator`).
- **Honest tests:** no `cfg(test)` in `src/` and no `*_for_test` items. Tests
  live in each crate's `tests/` suite and reach the real public boundary.
- **Small, curated surface:** public items take at most 6 generics and
  6 arguments. Crate roots re-export a deliberate `pub use` list. Home and the
  host consume relational exports. The host consumes Home exports. Each unused
  export needs a recorded reason.
- **Module DAG inside each crate:** a crate's top-level modules may not form
  a cycle.

### Deterministic parallel compute

Only `worth-exec` creates worker threads in core production code.
`tools/choke_audit.py --check` confines thread creation, imports of
`std::thread` and Rayon to that crate. The edge shells hand blocking I/O to
the one exception, `worth_http::Worker`. Scoped workers borrow inputs and
callbacks. An explicit `ExecPool` keeps a fixed team across indexed batches
and runs nested calls on that team inline; the host does not re-export it,
so applications reach parallelism only through a `Work` a platform owner
issued (`issue_root_work`). A Home configuration and its clones share a lazy
`SharedWorkers` team across query, live evaluation, ordered write, managed
job and merge review roots. Admission counts callers and helpers together
for each managed job and outer ordered batch. A waiting caller can cancel.
An idle root holds no slots. Nested ordered maps reuse the caller’s slot
and claim work alongside spare helpers. Each helper returns its slot when
it finishes, so a plain `map_ordered` can recruit it at the next item
boundary. Checked maps and ordered waves decide whether to speculate
only at their first item. That keeps memo accounting and conflict
registration on the same opening state as their speculative reads.
Each root owns its ledger and cancellation token. Detached work owns
its own team.
Verus checks the reservation and return arithmetic in `kernel/lease.rs`.
Rust supplies the atomic updates and returns each grant on guard drop.

`Work::map_ordered` and `Work::speculate_ordered_waves` share one evaluator
and one settlement loop. A wave evaluates a contiguous ready prefix against
an immutable base. If the first item is unready, its evaluator runs alone
and can report a missing dependency. The caller supplies a pure evaluator
that returns a proposal and its observations, including empty probes.
The conflict predicate compares those observations with the actual writes
of earlier successful stages in this wave. A negative answer guarantees
that the proposal, observations and charges are still valid.

Settlement visits input indices in order. A conflicting item, a speculative
error after the first item, or an attempt whose charges may change under the
remaining budget runs again against the current state. Settlement debits the
chosen child's charges and passes its proposal and observations to serial
`apply`. A successful stage returns its actual write footprint, which can
be empty or include additional writes. Only this footprint enters the prefix,
including after a retry. A stage refusal keeps the accepted charges, drops
the candidate and returns the original error without staging later items.

Each wave counts its longest span. A speculative unwind cannot preempt an earlier error
or refusal. A reached evaluator unwind preserves its charges and reports
`WorkerPanicked` with its original input index. Settlement checks cancellation
before admitting the next item. A stop observed inside a child still latches
immediately there. The caller receives a new state only after the last wave
succeeds.

**Stops and faults inside a callback.** Only the `Work` a request runs under
may report a stop: a spent budget, a cancellation or a timeout. Only the
store may report a read it could not make. A rule, scoped invariant, gate or
producer meets both through the reader it is handed, and the reader keeps
the first one. When the callback returns, that stop or fault is the answer,
whether the callback passed or named a violation: a fault wins over a
violation, since the callback decided over rows it did not have. So neither
becomes a rule violation, a stored refusal or a settled output, and the head
does not move. Every such callback can charge the request for its own work,
with or without declared lookups. Rules and invariants use
`RuleChanges::charge` and `ScopeRows::charge`, where zero units only ask
whether the request stopped. A producer borrows the request's `Work` through
`ProducerReads::with_work`, and a memo's callback is handed it. A stop met by a memoized child
ends every demand around it, typed or not. A nested scope's own ceiling
(`Work::nested`) stays local to that scope. A producer that returns such a
local stop as its own is defective (`ProducerDefect::LocalStopEscaped`): the
commit it settles for did not stop. A demand is kept for other
requests only if its own work and the descendants it settled encountered
no refusals (`Work::refusals`). Lean `stopped_attempt` proves the stop and
retention rules for arbitrary callbacks. Rust tests verify that a discarded
attempt or speculative sibling cannot invalidate that demand.

A merge preview, review or readiness spends the bounded root its host issued
(`ExecutionProfile::merge_reviews`), its trial settlement included. A durable
seal, a reconcile and a gate at the writer keep their own root. No caller
cancels it, except an action that called `OpsDraftAdvancedExt::limit_settlement`, and then
only until the WAL admits its cut.

## 3. The fail-closed front door

The relational lifecycle decides which operations may enter. Closing stops
new work while allowing workers to report outcomes during the drain. A
lost race restarts governance, keyed actions and job staging within the
same eight-attempt limit. An explicit head precondition stays fixed.

Home installs the published root and releases transaction events in log
order. A later installation waits for any gap in the feed to close before
its event becomes visible. This covers scheduled actions, reconciliation,
reference transactions and governance. On first applying a declared sharing
default to main, Home records the decision in the same write. An administrator
can then make main private and the setting survives reopening.

Branch listings and cherry-pick source selection each use one snapshot.
Redo tests ancestry on that snapshot. A line that has rewound behind the
current head cannot be a future, even if its original fork point matches.
Counter merges count overlapping contributions once per origin. Stored
floating-point values are finite and have a single representation of zero,
so ordered parameters and expression comparisons agree.

### Principle #0

> The host keeps no authoritative copy of spine truth and does no
> enforcement the spine does not perform.

Scoped invariants (`Scope::row`, `children_of`, `partition`, `table`, `changed`) are
lowered into the `worth-relational` commit and merge fence. Every movement
of a head enforces every declared invariant: a write, merge, cherry-pick,
revert or gesture adoption. A rule may follow declared paths
(`WorthInvariant::FOLLOWS`) of one to four relations (`MAX_FOLLOW_HOPS`),
each hop joining the entity the path stands on, checked when the program
assembles, and read the rows each path reaches at its end. The spine walks
a path with `walks::breadth_first` over the draft, registering every edge
it reads, so a concurrent change to any hop runs the commit again; a cycle
re-enters a row only on a later hop. A path entering more than
`MAX_FOLLOW_NODES` rows refuses the commit with `FollowBudget`; it is never
cut short. The spine decides a row again when it changes, when an edge on
any hop of its path is added or removed, and when a row at a path's end
changes, walking back from the change over the graph the movement leaves.
Rows and edges no rule follows do not run it. Because the
spine owns the check, it can rebase same-branch writers safely:

- A commit whose reads (row visibility and every invariant's scope) were not
  touched by a concurrent commit lands on the first attempt.
- A commit whose reads were moved runs its write closure again on the new
  head.

A changed-row invariant receives the prior and candidate images of its
affected subjects. Its metered lookups share the ordered editor's index
roots, predicate tracking and exact spatial refinement. A disclosed attempt
filters hits and prior endpoints under its opening authority. The writer
fence repeats even empty predicates on the landing head.

A class root may declare `frozen_when(STATE = ItemState::Released)`.
Home binds the root, state field and encoded variant to the declaration
fingerprint. Relational checks the effective authored delta after settlement
for actions, merges, cherry-picks and reverts. A fast-forward checks the
receiving head against the proposed tip under the same writer fence.
Fast-forward and three-way previews check the changes and owners visible
to the reader. Each changed row and outgoing relation, including identified
payloads and persistent names, follows its source’s ownership chain on both
sides. A `disclosed_with` child points to its parent. An `owned_by` child
follows the inverse owning edge and can occupy a separate cluster.
If either image of the root is frozen, only its state may change within
that class. Thawing and editing therefore require separate commits.
The check records the parent state and ownership reads for rebase.
A visible owner is named in `Error::Frozen { owner }`. Incoming references
from outside the class and recomputed outputs remain independent.
A commit pin still identifies the historical contents.

A branch policy's gates (`WorthGate`) decide movements of a governed
branch's ref, undo and redo included, in the same fence. The audit-only
commit for emergency elevation is exempt so a responder can obtain a
temporary bypass while a gate refuses. Any domain write still runs the
gates, even if the same commit carries an audit. Unlike an
invariant, a gate judges the movement itself: `Landing::movement` tells a
commit, merge, fast-forward, revert and undo or redo apart, and
`Landing::actor` names the principal moving the ref, to compare with a
`Principal` field the rows disclose rather than with a commit log.
`Landing::now` gives every gate the home clock for that decision. If the
clock advances after sealing or previewing, the writer checks the gates
over the actual candidate at the instant used for the WAL record, before
publication. A late refusal cannot add a bypass to a sealed commit.
`Landing::edits` lists the pins, tags and freezes published in the same
frame, so a release gate can refuse a merge that lands without them.
`Scope::changed()` reads only the rows the movement changes, deletions
included, each with how it stood before (`Row::before`; a deleted row has
no value after, and `Row::exists` is false). Which rows those are is the
movement's own, so it stays out of the rule digest, and a merge's
readiness reports such a gate `Unknown` until the merge itself decides it.
A partition scope reads only its partition, before as after: a row
brought in from another partition stood nowhere in it (`Absent`), as a
created row did not, so a reader of the partition is told the same
readiness whatever the other partition held. A gate may follow paths as an invariant does
(`WorthGate::FOLLOWS`) into rows other owners hold, but its verdict reaches
whoever moves the ref, so it reads only what their entities declare
`public_projection` (`Row::projected`), along links the gated row or the
reached row holds. The spine loads no other cell of a reached row. A changed
link or reached row brings the gated rows behind it into `Scope::changed()`,
whichever owner's edit moved it and after required producers settle. A
readiness decides no such gate: it is `Unknown` until the movement. A
program transition moves the ref as the principal it was authorized for, judged, like an actor, at
the instant it commits. A gate judges the full candidate. A refusal may
run the check again over rows disclosed on the input heads and candidate
for the mover's actor and purpose. The first disclosed refusal in policy
order can name a declared public tag and a subject in those rows. Home
fences the answer against that root before release. A hidden-only failure
blocks publication with the ordinary read denial, and so does a hidden
row whose followed path passes its budget: `FollowBudget` is told only of a
disclosed one. Messages stay private.

The host owns only the typed projection of the program, approved application
metadata, and caches that can be dropped (memos and live controllers).

### One write path for latest and reviewed actions

```rust
session.act_keyed(key, Edit { .. })?
let plan = session.plan((shown.head(), key, ApplyBatch { .. }))?;
session.execute(&plan, Some(proof))?
```

- **Action basis.** The derive sets `WorthAction::Basis` to `Latest` by
  default. Declaring `basis = reviewed` sets it to `Reviewed`. These sealed
  types select the accepted plan input at compile time. Both
  enter the same `Session::act` admission and publication path.
- **Installed actions only.** `A: WorthAction + InstalledAction<P>`, declared
  with `#[worth_query_host::action(...)]` and listed in the program (`P: Declares<Action, A>`).
  Caller closures never receive a `Draft`. Any declared `with = Resource`
  dependencies are provided on `HomeBuilder::provide` / `provide_from` and
  verified at `open()`. Each row write (`insert`, `insert_keyed`, `insert_child`,
  `insert_owned`, `reparent`, `move_scope`, `set`, `add`, `delete`, `relate`,
  `unrelate`) is bounded by `A: Writes<E>` / `WritesField<E, F>` and per-field
  `#[worth(written_by(...))]` / `initial = ...` authority. Draft reads and
  index probes are strictly bounded by declared `reads(..)` and `probes(..)`.
- **Staged group reads.** `OpsDraftAdvancedExt::staged_total::<R>(&at)` uses the
  pin's group address for signed reductions and returns a `SignedTotal` with `count()` and `sum()`.
  It requires no write permission on the member type.
  `Draft::query` still reads the starting head. For a total,
  the spine checks branch entry and owner visibility against committed
  authority, including both placements after a move. Every reduction input
  must be observable there before the bucket lookup. Nonnegative floors
  require open inputs at assembly. A newly placed owner
  requires a negative base lookup and creation authority. A deleted,
  missing or hidden owner yields `NotFound`.
  The draft visits pending keys (including equal writes), deduplicates
  changed subjects and applies their before and after contributions to a
  shared copy of the measured root. The copy dies after the range read.
  Only ordinary settlement can publish a root.
- **Measured invariants.** A `nonnegative` rule binds the installed slot,
  owner class, ordered input fields and unit to the rule digest. Its
  public dependencies are the authored fields. Every checked stage forms
  the union of departed and arriving buckets, skipping equal contributions.
  A single scratch root per slot supplies exact signed totals for all of
  them. A negative sum refuses the stage before publication. Empty and
  zero both pass. Blind writes record the same base probes as explicit reads.
- **Publication after a group read.** The first base pair for each
  declaration, owner and bucket stays in the probe set across later reads
  and rollback. On movement the fence asks the receiving root for that
  pair. Point and range reads also protect the touched members, placement
  and authority. A compensating transfer between untouched members can
  rebase. Moving either member depends on its original price even when
  the action moves it back. Home-only writes and effects use the same
  fence, including the second check after a concurrent home change.
  An action publishing nothing has only an attempt observation.
- **Scope moves.** `Draft::move_scope` delegates to `Tx::move_scope`.
  The directory records the new scope under the same identity. A class
  owner and up to 512 co-disclosed children keep their shared cluster.
  Other entities follow `cluster_of(scope)`. A cluster change moves presence
  and authored fields together and the graph settles outputs at the new keys,
  including composite index and unique projections. The commit checks both
  write grants, incident edges and claims before publication. The live
  release fence judges the old and new placements at their respective heads,
  even when only the directory changed.
- **Placement conflicts.** A move uses the ordinary commit and three-way
  merge transitions. Equal moves share the original field base. A move
  within a cluster merges with independent field edits. Divergent destinations
  or a cluster change concurrent with an edit produce a directory
  `PlacementConflict`. Choosing a side selects its placement and fields together.
- **Idempotency.** `act(input)` commits anew unless the action declares `once_per`.
  `act_keyed(key, input)` commits at most once per branch key.
  The receipt binds the principal, action, subject and request. A matching
  retry returns the original `Made` identities. Reusing the key with any of those
  changed is a conflict. Every keyed attempt requires both `Enter` and
  `Commit` on the branch before the host checks the key.
  `Session::with` takes the same `Plan`. It decides the key before
  drafting, seals the receipt into the previewed commit and holds the key
  until `publish` lands that one settlement or the preview is dropped.
- **Effects on speculative branches.** An action declared with
  `effect = external` is refused on a speculative branch (a memory-only fork
  or an unadopted gesture). Ordinary forks remain inert. The Home
  owner can explicitly create a durable `fork_feature` from a dispatching
  source under its fork authorization. Its execution class survives WAL
  replay and checkpoints. It permits external effects and keyed records,
  leaving schedules, secret custody and governance with production.
  Durable previews may record held intents. Their origin prevents dispatch,
  even after a merge or a change of Home posture. Deleting the preview
  cancels its pending work and retains its ledger history.
- **Required abilities.** An action declared `requires = <Ability>` runs
  only for a holder of it on its subject row. Admission decides it before
  a keyed run replays its receipt, and the commit decides it again
  through its tracked facts, so a revocation landing mid-attempt refuses
  with nothing written. A fresh-auth challenge checks this same ability,
  defaulting to `Write` only for actions without `requires`. A schedule
  supplies neither a subject nor a proof, so it cannot fire either kind
  of protected action.
- **Linking without write.** For a relation with `target_ability = <Ability>`,
  adding or removing a link needs `Write` on the source and the declared
  ability plus `Read` on the existing target. Merges, replay, gesture
  adoption and undo/redo preserve those requirements. Editing a target
  field in the same change still needs `Write`. Deleting a target with
  `on_delete = detach` cleans up even unreadable sources. An explicit
  unlink still needs source write access. Branch movements apply the same
  cleanup rule in the direction of travel. Undoing a deletion restores links
  and requires permission on both ends, so a hidden endpoint can block undo.
  Policies cannot inherit grants through such a relation.
- **Approvals for automatic detach.** Deleting a shared target can detach
  hidden links. This cleanup triggers neither `TouchedScope` nor
  `TouchedEntity` (`ApprovalTouch::Table`) on the surviving orders, even when another branch has
  already removed the links. Govern the deletion on the target's own scope
  or table. Aspect rules cover application fields and set members only.
  A relation kind sharing an aspect's number cannot trigger its rule.
- **Persisted grants.** A grant row stores the mask of the 12 built-in
  abilities and, after its other fields, the canonical digest of each
  domain ability in ascending order: never a position in a declaration,
  so reordering or adding abilities moves no persisted grant. An unknown
  built-in bit or an unsorted or repeated domain list makes an allow or
  deny corrupt. Dropping even one deny right could otherwise grant access.
- **Placed principals.** A program's one principal entity
  (`#[worth(name = "..", principal)]`) is the table principals are
  minted in: `OpsDraftAdvancedExt::place_principal` places a registered principal on a
  branch under that id, so relations and path rules reach it; one already
  placed where the writer cannot see it refuses as absent, exactly as one
  never registered does. The home keeps its standing, never rewound; the
  branch keeps only its row and edges. Edges between placed principals move the branch's relation epoch
  like any other edge, so a path rule over them decides, and wakes live
  reads, on that branch alone.
- **Action approvals.** A declared `quorum` uses the same `QuorumExpr`,
  tally and bypass rules as a merge. A typed `Plan<A>` keeps the
  subject, canonical input and digest together. Every entity quorum names a
  required case producer with `approves`. The producer runs with confined
  reads and returns a typed output bound to that call. Preview, approval
  and execution require complete subject disclosure before digest comparison. A withheld field and an
  absent subject both return `NotFound`. Execution rechecks disclosure at
  commit time. Readiness returns `Unknown` when the subject is withheld or the
  reader cannot see other principals. Hidden approvals never affect that
  reader's counts or discards. `ReadinessReason` distinguishes hidden
  accounts from missing author evidence. Each write reports only the
  submitting principal's vote through `ApprovalOutcome`.
- **Case approvals.** The digest binds
  action name and version, subject id, canonical input, case name and
  version, and canonical case output including ordered answer identities.
  The vote account and single-use spend remain scoped to Home and branch.
  Case evaluation runs under the current reader at preview, vote, readiness
  and execution. Each execution attempt walks each referenced answer on
  its transaction root and fences publication to that head. The earliest
  case or answer deadline bounds the commit. For a new execution a changed
  digest returns `StalePlan` before a step-up challenge or spend. A matching
  committed receipt still requires current authorization and step-up, but
  replay never evaluates the post-commit case. Branch publication
  actions declare `branch_quorum` and use the contribution review. Signed
  branch publication keeps its own exact-head authorization.
- **Approval lifetime.** Home-tier `Approvals` holds one replaceable row per
  branch, action, subject and approver in a separate key range from merges.
  Before each write attempt, `ActionRun::seal` checks the digest and counts
  active principals with current subject read access and clause abilities.
  The commit repeats the tally at seal time to catch grants that expired
  during execution. The publish fence covers these reads and the
  single-use digest in `SpentNonces`. Rollback spends nothing.
  Rewind leaves the spend intact. The commit records counted approvers or
  the rule bypassed by an authorized executor.
- **Distinct authors.** An action clause with `distinct_from_authors`
  excludes the subject's creators and editors across both parents. For a
  replayed merge, only source commits that changed the subject contribute
  authors. Branch merge reviews retain their whole-merge scope. Each action
  author walk shares `RelationalLimits::author_commits` (1,024 visits by
  default) across ordinary ancestry, replay origins and
  replayed merge ranges. Exhaustion yields `AuthorSet::Unknown`, so a
  separating clause cannot count approvals from a partial history.
- **Step-up authentication.** `fresh_auth(..)` actions spend a single-use
  `FreshAuthProof` in their own commit.
- **Program nonces.** `OpsDraftAdvancedExt::spend_nonce(space, digest)` spends a
  program's single-use digest in `SpentNonces` aspect two, keyed by
  `program_nonce_key(space, digest)`. It returns false when
  the digest is already spent. `OpsDraftAdvancedExt::is_nonce_spent` and
  `Draft::record::<R>` read through the attempt's read set, so a commit
  that spends the digest or changes the record meanwhile reruns the
  attempt. Undo, checkout and fork leave a spent digest spent. A restore
  re-spends digests spent after the point through `LaterRevocations`.
  `OpsSessionExt::is_nonce_spent` and `IsolatedHome::inspect_nonce_spent` read
  the same row; `IsolatedHome::inspect_record` reads a keyed record of a
  restored or isolated home.
- **One code path.** The guard (rule F) requires every authenticated
  transaction to open through one function, `Core::open_tx`.

### Self-service governance

`Home::govern` installs root grants. A `Session`
changes grants and memberships only on the session principal's own
authority, through one spine door, `Tx::govern`: a grant delegated from
a live, delegable allow the principal holds, which it only narrows; a
revocation by a holder of `Protect` on the target or by the grant's
delegator; membership of a group whose row it holds `Protect` on, never a
principal (registered, or any row of the principal table the spine's
schema names), whose every grant a member would hold. The home rows
these change reach every branch, so each change requires a session on `MAIN`, and a row's `Protect` is decided on `MAIN`'s head for a
principal entering it by right: an edge or placement a fork holds protects
no home row. Each change is judged on tracked facts when it begins and
again as it seals, writes no branch (so needs no commit right there), and
every refusal is
the same `MissingRight` for `Protect` on the target named, whether what it
named exists or not. A revoked parent withdraws every grant delegated
below it, and the posture lanes that follow delegation move the holders'
live views at once.

### Managed producer subjects

`WorthSubject` binds ordinary producers to entity references,
`GroupRef<G>` addresses or `ComponentRef<C>` addresses. Each named `WorthGroup` installs one managed
writer shared by its producers. Its inputs are the child population, the
disclosure owner reference and the open key fields. The settlement frontier
waits for upstream writers and unresolved donors, including withdrawals of
emitted members. A reverse posting recovers the previous address after the
old fields disappear. The writer batches removals and additions per touched
address before deciding birth, continuity or retirement.

The ordered row store holds an owner-partitioned directory point for each
key, with the full encoded tuple checked against its digest, and a member
range ordered by ID under the occupied incarnation. Each incarnation is an
internal co-disclosed child with ordinary producer nodes, ownership and
name settlement. An empty commit boundary retracts all descendants and
ends the incarnation. Reads resolve the address in the selected head after
checking its owner. Branch import resolves emitted references in the key
before binding descendant slots to their local incarnation. Field reads
inside a producer retain their ordinary dependencies, independently of
membership maintenance.

A `WorthComponents` writer feeds the same occupancy step with the net
changes of least mobile label. The member reverse posting stores the
immediate owner and label. Direct relations use their two native half
indexes. Each authored link row keeps a final image and endpoint postings
in the branch's group index. The adapter reads the opening identities and
settled endpoints of changed links and the incidences of members changing
mobility. It validates immediate owners before admitting a connection.
The partition engine requests adjacency only while walking a cut, and
requests losing member ranges on pure joins. The branch owns these
postings, so a fork shares them and a merge repairs the target from the
landed authored edits. Pins check disclosure and read the selected head's
reverse posting. A same-commit cut and replacement can leave all producer
addresses intact.

### One read door: `Session::pin`

- `session.pin()?` returns a `ReadHead`: one commit, disclosed to one
  principal, immutable and shareable. `pin_at(PinTarget::Commit(commit))` reads history,
  and `pin.diff_from(&earlier)` (via `worth_query_ops::OpsReadExt`) compares two pins, under the authority that
  holds today.
- `pin.reduction::<R>(&at)` and `Reads::reduction::<R>(&at)` read one
  co-disclosed group. Each registered reduction has a typed tree ordered
  by owner, key, declared order fields and immutable member id. Its fold
  combines adjacent runs in this order. Opening a home checks the summary
  laws on the declaration's samples. Before a range lookup, the view checks
  the owner at both placements and every input field under current rights.
  Missing authority yields `Whole::Undisclosed` without observing group
  membership. A visible empty key yields `Whole::Known(S::empty())`.
  Required producers consume complete summaries in settlement order and
  their outputs inherit the policies of all declared leaves. A retained
  head can survive repricing and bucket edits on its forward line.
  The branch, original head selection, rewind generation, owner placement,
  grant basis and incoming via range (count and newest write) must still
  support disclosure. A failed continuity check yields `SnapshotStale`.
  A concurrent change of head, movement generation or disclosure posture
  during the read forces fresh admission before releasing a value or error.
- `pin.diff_from(&earlier)` compares two disclosed projections. The views
  must share a home, principal and purpose. Each update carries the exact
  `FieldId`s in declaration order. Commit diffs, previews and change streams
  use the same table and field registries.
  `pin.edge_diff_from(&earlier)` uses the same two-view release fence
  and compares directed pairs of declared relations. Each side checks
  both endpoints and any identified edge row. With equal disclosure
  filters and unchanged placements, only structurally changed forward
  edges need checking.
- `pin.why_changed(id, field, limit)` (via `worth_query_ops::ReadHeadOpsExt`) follows first parents from the pinned
  commit. The view filters writes by their disclosed effects. Branch read
  authority gates commit metadata and branch `ReadSensitive` gates the actor.
- Answer evidence uses the same paged parent cursor. The asking action
  writes the recorded basis commit ID to a dedicated evidence field in
  its immediate child. This leaves a distinct write across equal results.
  The walk checks that stamp, ignores restamps, follows a matching source
  when the target did not carry that field, and compares the source to the
  merge result. Otherwise the memo's logical row routes and spatial crossings
  select steps for disclosed comparison. Crossing a relation epoch retires
  whole-relation observations because adjacency diffs require a shared
  epoch. Other reads compare directly across the step. A single difference
  retires the answer on that line, even after a revert. Undo can select a
  prefix before retirement. The optional checked prefix names an immutable
  commit under its disclosure fence.
  The Home samples its monotone clock again even on a hit.
- `pin.row(id)` requires a full row and `pin.get_row(id)` returns an optional
  full row, as on a draft. Both snapshot reads require `E: AllOpen`.
- `pin.view::<E>(id)` returns the generated `<Entity>View`. Open fields appear
  as values, `sensitive`/`capability` fields as `Disclosed<T>` (`Present`,
  `Absent` or `Withheld`), and `SecretField<T>` as `Sealed<T>`. Making a
  field's policy stricter makes every whole read of that entity fail to
  compile.
- **A hidden row answers exactly like an absent one.** This holds for `get_row`, `get_view`, `row`, `view`,
  `exists`, `query`, `walk`, `neighbors`, `edge`, branch `lookup` and merge
  previews; a graph read never enters a hidden row, nor follows an
  identified edge whose own row is hidden.
- **One code path.** The guard (rule F) requires every view to come from
  `Core::open_view`. Rule G requires that only `worth-authz` creates a
  `DisclosedField`.

### Batch disclosure and query plans

`ReadView::fields_many` sorts and deduplicates entity IDs. A batch shares
one authorization context for the selected commit and the same head
fence for every historical row. Visibility precedes bundle lookup. Each
visible row contributes only the requested aspects in request order.
`fields` uses the same path for one ID. The host decodes batches in
`disclose` under the pinned view that selected the candidates.

An ordered query uses a leading key bound and requires every declared
index key to be open. The view projects the union of index candidates
once. The matcher checks all predicates on disclosed values before
ordering and paging. `OpsQueryPageExt::plan()` reports `Scan` when no index
can narrow the read. A declaration with `require_index` must have a
usable path even when all optional parameters are absent.

`project_many` returns the typed entity reference alongside each projection,
once per distinct visible ID in entity order.
`neighbors_many` and `neighbors_in_many` reuse one-hop adjacency and
count visible source-target pairs in canonical order. A shared target
is projected once per batch. `ReadHeadOpsExt::rows_projected()` (in `worth-query-ops`) counts
only rows disclosed to the reader. Physical work on hidden candidates
remains private to the engine.

### Causal inspection and persistent names

A pinned snapshot opens a fenced read view at its commit. The view uses
the selected derived graph or hydrates it from the same commit's rows.
Inspection never publishes a revision or wakes subscribers.

- `why_derived` follows the recorded reads from `Graph::explain` breadth
  first, and climbs from a keyed child through every parent that published
  it to the row's own producer, with each reader's disclosure checked. The result names each distinct input once, under its first
  reader. A range contributes only disclosed fields within its bounds.
  Formula admission reads stored expressions to rule out cycles. The
  explanation follows evaluated values, while invariant matching uses
  the declared field for both the stored expression and its value.
- `impact` follows the reverse indexes through the same `extend_cone` used
  for invalidation. It orders visible outputs by distance and field
  coordinate. It also lists invariant declarations that read the subject
  or a returned output, including declared follows, without looking up
  neighboring rows.
- Row producers already record ownership on the branch. Forward inspection
  visits the writer's ownership range, projects disclosed child fields and
  continues through their readers. Backward inspection follows the child's
  source record to the disclosed writer. A required output with no public
  field contributes its disclosed inputs.
- A recipe can name its output with `publishes` and `WorthQuestion::about`.
  Inspection visits metadata one memo at a time without loading the
  output. Named readings store packed row, aspect and child references.
  Their inputs include direct field reads and returned query and spatial
  hits. A named child contributes its output coordinate to the parent,
  while validation retains the transitive dependency set. Inputs are
  charged with the reads, so an answer with too many is not kept and has
  no explanation. Inspection
  selects valid records of the pin's branch, program, posture and relation
  epoch and checks both ends for disclosure before walking. Temporary
  reverse edges share the signal cone walk. Authored leaves use
  `why_changed` and branch account disclosure for their defining commits.
  Retiring a memo also retires its direct explanation.
- Both take a finite `CausalBudget`. The subject is at depth zero and
  costs no node. The view checks row and field disclosure and maps
  formula sources and results to their declared field before charging
  the caller. Only an omitted visible field sets `truncated`. The signal
  walk has its own graph capacity bound so hidden readers cannot crowd
  out a visible answer. Lean's `filter_causes_non_interference` proves
  the node limit and truncation bit depend only on the ordered visible
  subsequence. The host replays its vector against both twins.
- A page fault can leave a materialized output readable with its producer
  deferred. Inspection reports the retained fault when the explanation
  needs that producer or impact reaches that disclosed reader. Unrelated
  paths remain inspectable.
- `lineage_of` reads the existing name index and returns the entity's
  current name with its immediate visible parents and successors.
  `LineageSource::visible` checks each name, including a retired holder's
  last scopes. No operation tag, hidden peer count or placeholder escapes.

- Each `NamedRef<S>` pairs with a tracked standing on the referencing
  entity. Settlement follows the selected head's owner gates, scheme,
  lineage and every successor. A missing gate withholds the whole answer.
  An interrupted or faulting read aborts settlement. A bound `within`
  link selects the target class through its field and native edge. The
  named child releases a projection, and the reader needs current sight
  of the linked owner. The use stays in its own owner's partition.
- The declaration compiler collects `ask` and matching `block(G)` picks
  for each reference gate, plus unresolved optional clears. The native
  multikey index has postings only for non-live standings. Its two keys
  distinguish confirmed breaks from incomplete evidence. A release checks
  destination postings in table, row and field order, including unchanged
  picks. Only failures reproducible through the mover's disclosure fence
  can supply a subject. Scoped actions track the partition predicate for
  optimistic concurrency and check it again after settlement.
- `Picked` presents an optional clear without a second authored write.
  Undo restores the original intent. Reads track resolution as
  well as the referencing row, so a new holder matters even when both
  standings are live.

### Tags, persisted readings and the trusted home

- `OpsSessionBranchesExt::tag` opens a fenced branch view. A slot is local to one
  branch, and only a target reachable through that branch's history is
  visible. `change_tag` compares that same visible value under the writer
  fence. The spine checks entry for the reader, direct-write authority for
  the principal without a purpose, and the new target's reachability before
  changing the home tag row. A stale comparison reveals no competing id.
- `MemoWriter::persist_answer` explicitly persists a reusable producer reading
  for a snapshot of that home. The spine memo row binds the full recipe,
  program version, disclosure posture and footprint to the producing commit
  and output. Nonempty direct footprints also bind the relation epoch.
  With an empty direct footprint, exact name and pair observations can
  compare disclosed answers across placement changes. Pair comparison
  includes coverage and checks the witnesses again. Other recorded reads still
  require the same epoch for durable reuse. After reopen, the first use compares the
  recorded observations through the saved and current views. A match
  installs a resident graph node. Publication tracks subsequent crossings
  on that branch. Losing the base commit costs a recomputation. Ordinary
  `JobContext::ask` remains a read with a resident cache.
- Gesture adoption can carry persisted readings to the parent. While a
  gesture is open, the host keeps bounded pairs of gesture and parent slot
  keys. Only after successful adoption does it compare the saved observations
  against the landed head under the same reader, purpose, effective authority
  and relation epoch. It rechecks witnesses and saves complete demand trees
  under the parent's own keys. It checks each tree against the resident byte
  budget and reserves one answer at a time, children first. Whole-relation
  observations require identical branch postures and safely miss on adoption.
  Cancellation discards the offers. A missing
  row, changed input or failed cache write costs a miss and leaves the
  adoption receipt unchanged.
- `OpsHome::fork_environment` names a durable preview of the captured session
  branch. Its branch reference shares a commit and two grant roots, the
  original basis and a flat overlay of edits and tombstones. Each right
  remembers the newest fork that excluded it. A later fork can narrow
  inherited rights without walking grants or past branches. Lookups still
  evaluate current principal standing, memberships, windows and row policy.
- Only the home owner can drive providers or seed a separate Home. The
  spine claims before dispatch and reconciles uncertain or orphaned claims
  by key. A separate Home fork shares the lowered program and binds schedule
  handlers to its own core. Its distinct Home id separates provider keys
  and binds secret decryption. Copied history and ordinary data remain
  subject to the same disclosure policy. Only new effects can dispatch
  after opt-in.
- One durable Home row controls schedule execution and effect destinations
  independently. A primary defaults to `Running` and `Live`. Every separate
  environment fork seeds `Paused` and `Inert`, including a fork of an
  already enabled preview. Both operator edits read and update the latest
  row under the Home writer. Branch history cannot rewind it. A same-Home
  preview stays permanently inert without changing the parent's controls.
- A paused tick or wake lookup checks lifecycle and branch before skipping
  the definition scan. Each running attempt reads the row through its draft.
  The publication fence checks the original stamp even for first activation
  and the frontier-only commit of a refused occurrence. A racing pause
  leaves unfinished work due. Resuming preserves each schedule's missed-tick
  policy and never enables dispatch.

### One live primitive: `Session::live`

- `session.live(query, pace)` returns a `Live` handle. Each `poll()` yields a
  `Frame`: `Reset`, `Delta`, `Pending { until }` or `Quiet`.
- `ExecutionProfile::live_evaluations` bounds one evaluation. The work ledger
  charges each disclosed candidate and its fixed projection slots before
  projection, then each ranked insertion or removal and each changed fold contribution. The
  spine enumerates visible ids before this accounting. A budget refusal
  leaves the last delivered frame intact and the next poll rebuilds.
- `Pace` is `immediate`, `debounce` or `throttle`, all on the home's clock.
- `.with_fold(field)` keeps a `count`/`sum`/`min`/`max` `Aggregate` of an integer
  or counter field current. An ordered map holds the rows in page order.
  Each bucket keeps a count, an exact `i128` sum and an ordered multiset of
  integer values for the extrema. Only the published sum clamps to `i64`.
  Each changed row costs `O(log N)` to update.
  `.grouped(key, field)` keeps one per disclosed key value instead:
  a changed row touches at most its old and new bucket, and a frame tells
  `GroupDelta::Upsert`/`Remove` for the buckets whose fold changed. It
  reads only the query's filter and parameter fields, the key and the
  folded field, never what the query selects or orders by.
- **Footprints.** A live handle narrows its `worth-home` subscription
  to a `WatchFootprint` of the tables and the aspects its evaluation reads,
  from the moment it opens, so a row's birth or removal reaches it even when
  its entity declares no field. The release fence judges only changes to them and tells only
  those the reader observes. An evaluation re-reads only rows whose read
  fields changed as the reader sees them (`ReadView::changed_rows_within`)
  and rebuilds when more than `DensityAdaptive::budget(N)`,
  `min(N / 4, 4096)`, did. A `RowDelta::Update` carries a sparse
  `FieldPatch` of the fields whose disclosure changed. `LiveStats` counts
  only what the reader observes. `proofs/lean/live_footprint` proves that
  no change a view shows is missed, that deltas rebuild the fresh page,
  and that grouped folds match a fresh grouping touching at most two
  buckets per changed row, alike for withheld and absent fields.
- **Access plans.** Assembly resolves one `QueryAccessPlan` per query, from
  its parameters, the comparisons of its filter with constants and its
  order. Binding a call's parameters picks one index choice. A page reads
  through it, `Draft::query` tracks exactly what it read through it, and a
  live query is routed by it.
- **Predicate routing.** For key, range and box selectors over open fields the
  inverse tree stores (watch, interest) destinations. A footprint has at most
  one selector per table. A table without one tells its interests of any
  changed row, so `live_settled` narrows its rows and still
  hears of every change behind a gap. On a changed table
  each reader, purpose and field probes both disclosed heads. A stable
  posture allows direct lookup of the hits. Uncertain rows go to every
  member of that tree, and a posture mismatch or failed decision keeps
  the whole delta. Ordinary interests also receive the whole delta.
  Explicit aspect ranges still judge cell hits and directory moves, with
  empty-slice disclosure for an unrestricted range on a miss.
  `Home::notify_live` visits the ordered union once, including siblings
  on a shared watch. Only the footprint and release fence can publish to
  each query window. Authority interrupts and poll-time posture changes
  remain independent of hits. See the [fan-out measurements](live-query-fanout.md).
- **Callback lifetime.** Streaming queries register a dirty signal on their
  window. So does a page `worth-net` relays, on an interest of its own. A disclosure failure or
  authority change can wake an unarmed subscriber
  without publishing data or moving its cursor. A raise during a callback
  requests another pass when it returns. The live lock protects capture,
  replacement, retirement and the interruption fence. Notification and
  destruction of displaced callbacks happen after unlocking. A captured
  wake may finish after close. It cannot advance a replacement subscriber.
  Restoring a grant leaves earlier queued output invalid. A lagged poll
  drains the retained tail before unlocking so the next edit can wake it.
- `session.live_impact(field)` (via `worth_query_ops::OpsSessionExt`) returns session-local `LiveId` values in
  opening order. Weak references follow the current footprint through
  a fold or grouping and expire on close or drop. A separate session
  has its own list, even for the same principal.
- `session.changes()` (via `worth_query_ops::OpsSessionExt`) is the exact change stream. `on_dirty(cb)` wakes a host
  without polling.
- Live handles follow their session. An undo, a redo or a switch of branch
  arrives as a `Delta` of what differs between the commit last delivered
  and the head now, from one structural diff; a move of the reader's
  authority still resets.
- Revoking a reader's access moves their live views on the next poll. Edits
  the reader cannot see wake nothing.

### Static validation: `ProgramDecl::assemble`

`ProgramDecl::of::<P>()` assembles the program and is the one place each lowering
law is checked. `assemble` refuses the following before a home can open:

- undeclared or duplicate names;
- references that cross row scopes the wrong way;
- unauthorized queries and undeclared abilities; ability sets sharing a
  namespace, abilities sharing a name or an identity digest, and more
  than 256 domain abilities (also refused at compile time by
  `program!`);
- a `target_ability` relation that is symmetric, cascades, owns, is
  identifiable or touches a co-disclosure class;
- indexes and filters that cannot be evaluated;
- keys or indexes over fields with different disclosure policies;
- queries that order or filter by a secret field, or by a field kept aside;
- invariants that follow an undeclared relation, follow one across other
  endpoints or the same way twice, or reach into home or volatile rows;
- actions and producers without their row sets;
- governance windows that are invalid or undeclared;
- more than one principal entity, or one that is not a branch row of its
  own (owned, home or volatile, or in a co-disclosure class);
- repeated branch rules.

Opening the home then lowers the program and its policy into the spine's
schema, whose existing open-field rule covers placed principals too: a
path rule whose hop predicate compares a field not open to every reader,
on any table its hop reaches, refuses.

Compile-fail fences in `crates/worth-query-decl/tests/suite/ui`,
`crates/worth-query-open/tests/suite/ui` and `crates/worth-query-ops/tests/suite` refuse even earlier, at compile
time. They cover raw floats, raw byte vectors, unbounded text, forged
`FieldRef`s, undeclared writes, ownership cycles, settled producers without
`subject`, programs without `authorization`, and whole reads of gated
rows.

### Native write declarations

An entity or relation installs only the verbs listed in `edits(..)`.
The generated handlers go through the same installed action admission and
field checks as handwritten actions. The host checks every attempted row,
slot and edit verb, including assignments that keep the stored value.
An actor initializer compares the full principal identity at birth even
when the handler is a listed writer.

A batch executes its items on one relational transaction. Their reads
accumulate there. The verified join retains each additional action ability
and subject for commit-time revalidation. A failed item drops the attempt,
including earlier births and tentative writes. An item-local error retains
its index, cause, category and disclosure ruling. Settlement can also
refuse the transaction as a whole.

The native compile-fail inputs in `crates/worth-query-open/tests/ui`
snapshot rustc’s default human diagnostics. Each input runs separately
so Cargo cannot deduplicate explanations. Only the checkout prefix,
trailing whitespace and Cargo’s final build summary are removed. The
budget is one error and at most 28 lines on rustc 1.99.1, including
source spans, help, notes and the `rustc --explain` hint. The longest
cases are an undeclared assignment and a derived field write. Both the
test and source guard reject internal assignment dumps, platform rows,
generated helper names, placeholder lists and numeric field indices.

The field-marker comparison used `cargo check -p fund-workbench` with
eight build jobs and warmed dependencies. After a package-only clean,
the const-index version took 1.332 s and nominal markers took 1.412 s.
Touching the library root for each of five incremental checks gave
368, 357, 365, 361 and 352 ms before, then 410, 369, 355, 357 and
349 ms after. The median dropped from 361 to 357 ms, within the 15%
regression limit. These samples isolate the marker change before the
consumer migration.

### Blob custody, publication and collection

`Session` uses the home's existing content-addressed store. A
`StagedBlobId` encodes the home, lease and deadline. The authoritative
home row records its principal and, after upload completion, the exact
object reference. A ticket can cross a process restart. Knowing its bytes
alone grants no right to resume, attach or abort. A missing ticket and a
ticket held by another principal receive the same refusal.

`Draft::attach_blob` binds one ticket to one entity and declared field.
A whole-row replacement can preserve a disclosed, unchanged blob slot.
A withheld slot refuses matching and mismatching references alike. The
writer registers an attachment only after the target write succeeds.
Sealing checks the actor at the home clock and compares the settled field
with the staged object. The same delta publishes the field and replaces
the custody row with an owner-only receipt. This receipt holds no blob
reference and expires at the original ticket deadline. The read fence
rejects a competing spend. A refusal leaves custody intact, and the
keyed receipt answers a retry before the action can spend its ticket
again. Undo moves a branch without restoring
spent custody.

Whole 64 KiB chunks become durable after the segment and lease log sync.
Offset queries and resumed appends use the durable chunk count. They
check custody before inspecting the lease. An attached writer makes the
lease busy. A resumed writer verifies and hashes its prefix once at
completion, one chunk at a time using constant additional memory over the
resident digest index. A short tail remains volatile until completion.
During the upload handoff the object frame has its own identity,
so recovery keeps the original lease log until the finished ticket has
been published durably. The close census counts attached
writers and reader or publication pins. A parked log can survive close
and reopen subject to the store's recovery-epoch limit (two epochs by
default). `MaintenancePolicy` sets custody limits independently of recovery
epochs. Its defaults expire custody after 24 hours on the home clock and
retire up to 64 expired tickets per pass in deadline order.

The spine checkpoints before collection so recovery never needs to replay
a discarded branch's index extractor over reclaimed bytes. It marks home
records (including effects, compute checkpoints and finished uploads),
tags, branch heads, redo tips and pinned snapshots. A transaction pins
its starting commit and home records. Its views share the pin through
their last drop. A home-record snapshot keeps its own record root, even
when a later publication deletes the record. Walking parent commits
once per distinct commit covers undo and materialized producer outputs.
Branch forks and deletions share history without updating individual blob
counts. A separate environment copies retained bytes and omits upload
custody. The store protects active readers through their last drop, even
after deletion of the final branch. Object and chunk limits bound deletion.
Tracing runs outside the writer lock. Under it, the collector marks
pending publications and all branch, home and effect references appended
to the WAL since the checkpoint cut, then cuts the store's sweep. Even a
reference overwritten in that suffix survives until a later checkpoint
covers its replay. Deletion runs after the writer is released. A commit
pins every blob it names until it is published, and the sweep keeps each
blob pinned at its cut or since, so a blob named again meanwhile survives.
The blob index holds each object's chunk list, so deciding what to delete
reads no media.

`MaintenancePolicy` sets the periodic cadence (one minute by default),
per-turn memo, record, upload and blob limits, and a shorter continuation
delay (one millisecond by default). Each turn runs one bounded pass.
`HomeWork` schedules another after the delay when the pass reports more
work it can advance. To request another turn, blob collection must remove
at least one object, chunk or expired custody row. An oversized artifact
alone waits for the normal cadence even during foreground writes.
A pass that leaves nothing owed records the log position, the store's blob
revision and the next upload expiry. Until one of them passes, the turn
takes no checkpoint and reads nothing. A pass that met a limit, or that
kept a blob only for a pin or a snapshot, leaves the next one owed.

### Page cache

A `SharedCachePool` holds page frames and the nodes decoded from them, for
every home that shares it. `StorageBudgetEnvelope` bounds their sum: frames
plus decoded nodes never exceed `cache_bytes`. Each shard enforces an even
slice of that and evicts both kinds with one second-chance clock, so a page
read once in passing leaves the working set in place. Room for a decoded
node is made only from clean, unpinned entries. When there is none, the
reader keeps the node it decoded and the cache does not.

A store selects a private envelope or a shared pool. The last selection
determines the envelope for both pages and the WAL. A pool uses one shard
per 4 MiB of cache, clamped to 4–64 shards. The per-open index metadata
cache uses one leaf block and one internal block per 4 MiB, clamped to
1–64 pairs, plus four child lists and 128 child references per pair.
These metadata entries are separate from the frame and decoded-node budget.

### Exact offline checkpoint backup

`Home::backup` admits a pinned snapshot for the entire operation.
At the writer cut it refuses speculative branches and gestures and captures
MAIN. The checkpoint supplies the generation, through-LSN, owned page pin and
authority floor from the base manifest, not the writer after suffix replay.
With the writer released, the spine pins verified readers for the retained
blob set before releasing the checkpoint guard. Both locks are free during
archive I/O. Another checkpoint may retire that generation; close waits for
the admitted hold. No subsequent WAL suffix belongs to this archive.

Store owns a separate, exclusively locked flat directory. Names come from
the attempt and object identity, never from archive paths. `WRTBASE1` uses
little-endian integers. Its 272-byte completion descriptor contains the
eight-byte magic, version 1 and zero flags (u16 each), Home (16 bytes),
lineage, release and ordered declaration digests (32 each), generation and
through-LSN (u64), reserved epoch (u32), incarnation (u64), authority floor
(i64), canonical MAIN CommitId, top page and inventory digests, part count
and total immutable part bytes (both u64).

The inventory digest binds a u64 count then sorted, unique `(kind: u8,
digest: 32 bytes, length: u64)` entries. Page parts (1) contain a u64-framed
original body including its security header, a u32 link count and ordered
child digests instead of Store slots. Blob descriptors (2) contain BlobId,
u64 length, u64 chunk count and ordered native chunk IDs. Chunk bodies (3)
are stored once, including any partial final chunk. Verification checks the
complete page closure, exact chunk lengths and recomputed content IDs. The
empty blob has no chunks. Store syncs parts, inventory and names, rereads
the closure, then atomically replaces the descriptor and syncs the namespace.

Offline inspection checks the expected deployment and matches the receipt's
declaration digest to the archived manifest. The manifest and each WAL
incarnation bind the declared tables and the length of the ordered producer
plan. Home checks the retained prefix against the installed schema and permits
appended keyed writers only on fresh subjects, emission tables and emission
relations. A live archive can therefore span such an extension. Inspection
decodes program data in a private RAM store. It walks cold trees, recomputes
leaf measures and checks every parent edge, including reduction summaries and
child lengths. Graph history remains structurally checkable even when its
unretained blobs have been collected. Branches, redo tips, tags and attached
records retain content; upload tickets alone do not. Custody rows are
historical evidence, not resumable uploads. Inspection neither opens a
session nor runs application callbacks, effects or secret reveals.

### Continuous archive and offline prefixes

The single Store manifest owns one enrollment. The writer captures the
root and seals the previous WAL segment. A provisional hold charges later
appends while the checkpoint flushes. Its publication includes the cut,
generation, archive and attempt identities, lineage, release, limits and
`Starting` in one replacement. An external save followed by activation
binds the completed base ID. Until then checkpoint turnover is fenced.
After activation it cannot pass the acknowledged LSN. GC checks that fence
before upload expiry. Close can retry after the operator drains the tail.

The WAL lock protects projected segment lengths, encoded frame and header
charges, and the last unacknowledged use of each distinct blob. Ordinary
appends leave 4 KiB for maintenance. Incarnation records and closing branch
discards still count toward held bytes and can exceed the cap so the owner
can reopen and drain. Once the archive covers the tip, the normal checkpoint
bound on consecutive incarnations applies again. Checkpoint retirement
releases whole segments. A cursor borrows immutable frame offsets from the durable prefix,
including an active segment. A borrowed generation stops prefix retirement
until drop. Recovery rebuilds offsets from admitted spans and charges
from every uncovered delta. A tag can bring older history back into scope.
Replacement and deletion within one range never erase earlier dependencies.
A publication takes the blobs it charges from the change itself before
encoding it. Recovery takes them from the logged record, which has exactly
one encoding.

Each `WRTRNGE1` successor is located by archive ID, base ID and predecessor
LSN and digest. Its little-endian header commits the Home, lineage, release,
base, both prefix endpoints, frame count, inventory digest, total length,
part count and framed WAL length. The range digest chains the previous range
commitment, header and each u64-framed original WAL frame. The rolling audit
digest separately links the original stamped payload in WAL order, independent
of transport boundaries. These digests carry no signature.

A visible successor fixes the retry end. The exporter checks the retained
WAL and all parts again, replaces the identical descriptor and syncs its
directory before comparing and advancing the manifest. An uncertain flush
keeps the hold. A missing or damaged interval breaks offline verification.
A trusted range receipt bounds the entire check. Selection binds a base
marker or exact epoch and digest to the inclusive LSN. Inspection applies
the admitted prefix in private RAM via the same replay loop used at open.
Both checkpoint and prefix inspection validate the grant partitions,
including shadowed entries, and check held preview markers against their
ledger records. Only ledger records contribute to effect counts.
It can run deterministic index extraction. It never dispatches an effect,
runs an action or creates a serving environment.

### Isolated recovery

Offline verification authenticates an archive against the operator's
saved identity. Inspection reconstructs facts in private RAM and leaves
the destination untouched. To publish a child, `HomeBuilder::restore_isolated`
selects the checkpoint with an empty suffix. It delegates to
`restore_through`, which accepts only a verified prefix. The operator
supplies the expected source Home and deployment separately from the
distinct destination Home. The spine checks lineage, release and ordered
declarations before any index extraction.

Open, inspection and restore share `replay_prefix`. Each selected Store
record enters `apply` once at its original LSN and stamp. This preserves
effect numbering, authority, grants, keyed receipts and their watermark,
undo and redo history, and settled derived rows. Restore runs no actions,
new producer work, observers, drivers or schedule pumps. A speculative
point remains inspectable offline. Activation refuses that exact point.

Replaying an earlier point brings back the authority of that moment. After
rebuilding it, the spine compares every principal, membership, grant and
nonce row written by the rest of the archive with the rebuilt root. If any
access was withdrawn, nothing reaches the destination until the operator
applies the withdrawals or acknowledges the exact report. A checkpoint
verified alone has no suffix to compare, and reports none.

The child copies the retained blob closure and clears upload custody.
Store reserves a log floor above the source stamps and publishes the
checkpoint atomically with its inert MAIN, paused schedules, inert effect
posture and binding to the parent lineage, release and child identity.
An interrupted seed with only a reserved floor cannot open as a Home.
A lost reply after publication can leave a complete isolated checkpoint.

Only `open_isolated` accepts that binding on a cold start. The child has
no writable session, driver or secret plane. Inherited claims remain
historical evidence and do not block close. Reads use the ordinary
governed snapshot machinery, including current authority checks on
historical attachments. No process turns the child into a serving Home.

### Same-Home read replicas

The Store manifest records `InstallingReplica` before accepting a base.
The enrollment binds the Home, lineage, installed release, member, generation
and channel. Both roles acquire the same exclusive media lock in
`Store::recovered`. Only the writer path can reserve an epoch or obtain a
writable Store. An interrupted installation can resume with the same binding.
The replica owns a separate page cache even when both sites run in one process.

A verified checkpoint supplies the exact cut, authority clock floor, source
epoch and initial continuity digest. Page rehydration preserves the original
Home and secret bindings. The manifest moves to `Replica` after the pages,
object inventory and their names are durable. For each successor the receiver
checks the predecessor, frame, stamp, digest and exact dependency inventory,
streams any missing blob chunks directly into a leased upload on its own
`BlobStore` (zero scratch-archive restaging; already-present chunks write 0
bytes; `have/need` inventory exchange over `BlobTransferOffer` /
`BlobTransferNeed` transfers 0 wire bytes for already-present chunks), validates
replay privately, appends the original frame bytes to its WAL, syncs, and
advances the manifest in a **single** atomic replacement. An uncommitted WAL
tail past the manifest's `durable_through` is trimmed cleanly on restart,
conflicting histories quarantine the destination, and damage below the certified
point fails recovery.

Replicas also run the ordinary copy-on-write page-index checkpoint and WAL
retirement path (`ReplicaConfig::checkpoint_every_records`, default 1,024,
applied automatically inside `Replica::apply` via closure-scoped
`ReplicaStore::checkpoint_state`). Each replica checkpoint seals the WAL,
flushes dirty copy-on-write 4 KiB index blocks, and advances the replica's
continuity `base`, `checkpoint_lsn`, `wal_first_segment`, `page_index`, and
roots atomically in one manifest update before deleting retired WAL segments
strictly at or below the new continuity base.

Ordinary `Store::checkpoint` uses copy-on-write 4 KiB index blocks (`WRSTPIX3`:
`WIBL` 128-slot leaves and `WIBI` 128-way internal blocks in
`pages/blocks-<arena>.dat`, external child records in
`pages/children-<arena>.dat`, and a `<= 4 KiB` root in `pages/index-<gen>`).
Under the page mutex, a checkpoint snapshots only the dirty overlay and dirty
frame handles; all slot write-back, fsync, CoW block encoding (`O(changed_blocks)`),
and manifest publication execute outside the page mutex so frame-cache reads
never stall during sync. Full reachability reclamation, arena compaction, and
`pages/slots.dat` tail truncation run in an explicit maintenance pass
(`Store::reclaim_pages` / `Home::reclaim_pages`).

Relational recovery uses the same `replay_prefix` as writer recovery.
Publication replaces the point, authority time and immutable root together.
Earlier grants retain the root they pinned. No local incarnation, schedule
installation, effect reconciliation or grant edit runs on a follower.
The source borrows a durable range only while copying it. A checkpoint can
retire an interval while a follower is offline. That follower needs a new
base on fresh media and never delays a writer.

### Structural disclosure classes

`WorthEntity` fixes the storage profile on a disclosure root. Each child
uses its owner's associated profile, including across crate boundaries.
The field check uses the resolved Rust type, so a type alias carries the
same restrictions as its expansion. A derived binary record combines
its fields' reference categories and display-label flags. A manual
codec contributes unknown content even if it copies a scalar fingerprint.

Assembly sees all registered declarations. It walks from structural
roots through disclosure membership, aspects, producer inputs and
outputs, formula operands and index projections. The walk visits each
declaration once and keeps predecessors to explain a refusal from the
root. A custom extractor cannot certify a structural key. The walk
examines declarations only. Editing one class does not scan other classes.

The walk follows path and pair producers through their inputs and settled
rows. Only the engine-filled key fields of a structural settled row may
carry references. A pair can therefore use `SettledRef<R>` for either end
supplied by an earlier settlement, including a pair of pairs. Assembly
refuses reference payloads even when optional, and a join cannot bring
an ordinary root into the class.

A producer may return `RankedFootprint` in a structural class only when
a ranked stage names that producer in `footprint =`. This admits the
scheduling output without making it a structural record field.

The declaration binding distinguishes structural layouts and label read
sets on reopen. Required producers check tracked label reads before
returning a value. Memo footprints and explicit pair and path inputs must
cover their label reads. These checks constrain WORTH's addressing and
storage interfaces. They cannot infer the meaning assigned to an integer
or display string by arbitrary application code.

## 4. Four-layer verification

| Layer | Mechanism | Scope on `master` |
|---|---|---|
| **1. Inline Verus kernels** | Each kernel is the production Rust body itself, proved in place. Plain `cargo` compiles the exact code Verus proves. `kernel_suite.py mutants` plants body mutations and requires Verus to refuse each one. | 10 kernels: `value_codec`, `exact_sum`, `ptree_plan`, `exec`, `merge`, `signal`, `store`, `authz`, `relational`, `query_host` |
| **2. Lean 4 theorems** | `run_lean.py` sweeps every declaration for `sorry` and non-standard axioms, and checks each theorem in `theorems.json` against the kernel's type. Each project's `mutants.py` changes one rule and requires `lake build` to fail. Rust tests replay the Lean conformance vectors. | `authz` (ReBAC reachability, early exit, field non-interference, branch/data separation), `relational` (commit exactness, persistent naming, structural tree diff, entity bundles), `store` (reclamation, sealed WAL receipts, budget envelope, CoW index-block crash recovery & replica WAL-retirement safety), `exec_determinism` (ordered map and wave settlement), `signal_equiv`, `secret_custody`, `HostSoundness`, `SsoSoundness` (hybrid signatures, purpose attenuation, single-use step-up, indistinguishable refusals), `AdmissionSoundness` (plugin view non-interference, monotonic ingress, staging quarantine, fenced admission), `live_footprint` (live wakes, sparse patches, grouped folds), `composition/*` |
| **3. Quint models** | Apalache refutes every planted mutant within a step bound. Witness scenarios rule out vacuous invariants. Rust suites record ITF traces from real homes, and the trace models replay them. | host session lifecycle, store (blob GC, double-crash recovery, unified checkpoint), relational (semantic git, workspace undo), ReBAC, async/temporal lifecycle, effect ownership, restore after revocation, whole-system lifecycle |
| **4. DST + twin worlds** | `courts/dst-court` drives the real public APIs through long seeded sequences with injected faults, and checks an independent oracle after each step. `certify` runs twin worlds that differ only in what the reader may not see. | ptree, store, merge, exec/signal, authz, clock, cross-branch, relational home, derived completeness, indexes and text corpora, effect custody, restored access, host session, governance |

### Independent examination of a publication interval

A custodian exports the original archive through `Coverage::export_audit`.
The archive and the externally witnessed end serve different purposes.
Store admits the byte stream into private RAM, verifies the checkpoint
inventory, SHA-256 chunks and blob identities, and follows the original
`WRTRNGE1` descriptors through its normal strict WAL reader. Relational
opens each original record through `LoggedDelta::from_record`, then checks
the canonical column with its stock budget and follows direct blob references.
This includes Home changes, movements, logged effects, unreachable branches
and records with no account. Neither a checkpoint nor an export adds a publication.

Home admits the full logical size before packing WAL bodies of at least 1 MiB.
Packing keeps the fingerprint and late-bound clock in place and uses independent
1 MiB LZ4 blocks, with a second pass only where it shrinks the first. A record
that would grow stays raw. Physical packing leaves the hashed commit column
and its identity unchanged.

`WRTEXAM1` uses little-endian version 1 (u16), zero flags (u16) and object
count (u64). Each object has a u8 tag and u64 byte length. In order come
the enrollment base (1, attempt[32] followed by the exact `WRTBASE1`
descriptor), signed anchors (2), any witnessed checkpoint descriptors
(1, switch order), range descriptors (3), and parts (4). Parts are the
enrollment inventory and its objects in inventory order, then each range's
frame bundle, inventory and objects in order. Even an empty inventory has
a part. Archive filenames and indexes never travel. Checkpoint switches
commit descriptors only. Replay proceeds from the enrollment image.
Recovery limits cover the entire stream including framing and all objects.

`WRTAUD01` v1 signs a 356-byte message via the 32-byte
`worth.audit.anchor.v1` digest. After magic and u16 version come Home[16],
lineage, release, enrollment digest, serial u64, predecessor ID, both
endpoints, current base digest, ordered range commitment, key ID and policy
epoch u64. Each endpoint contains tag (0 base, 1 frame), LSN u64, epoch
u32 and rolling digest. Other IDs and digests are 32 bytes. The inventory
domain covers the fixed discriminator `WRTRLIST`, u64 count and ordered
range digests since the preceding anchor. The signed object appends a u8
count and one 64-byte detached Ed25519 signature, or outgoing then incoming
signatures on key change. The serial-zero message has a zero predecessor
and equal enrollment endpoints. A later equal endpoint requires a checkpoint
switch or key change. The prefix continues through either.

Only the offline devtools edge checks signatures with AWS-LC. Independently
held enrollment and terminal IDs and both LSNs fix the claim. An older
signed end cannot answer a newer demand. The Store Lean sequence proof
assumes injective commitments and trusted endpoint comparison. The bounded
Quint model covers retirement while signing is pending and exact retries.
Neither proves cryptography, custody, pre-witness origin or detection of
equivocation across isolated examinations.

### Continuous verification

`certify` judges three properties after every step:

1. **Fresh-view equivalence.** A live page rebuilt from its frames, and a
   live fold, both equal a fresh read.
2. **The zero-write read-only law.** Judging the reads moves no durable byte
   and no head.
3. **Twin-world S8 non-interference.** The reader sees identical frames, row
   counts, folds and observations in both twins.

`tools/proof_scope.py` decides which proof tracks a diff must rerun. Lean and
Quint never read Rust. A Verus kernel reads its module closure. Rust
conformance runs on every change. Proofs must run inline or be checked by
executable vectors and traces. Line pins are banned.

Ranked cohort settlement also selects
both the relational Verus kernel and the relational Quint track when its
production boundary, handoff, cohort or terminal settlement code changes.
The kernel proves the rank and stage comparison, claim judgment and sweep
obligation. The RankedCohortClose model checks transfers and cleanup in one
two-rank partition through eight transitions. Its ITF replay compares callback
order, committed holders and links with real host edits.

## 5. Structural three-way merge and S8 non-interference

**Merge is structural, not textual, and uses no JSON.**

- Every declared field is its own aspect (`SchemaAspectId` derived from
  the entity, field name and type), so merge keys are field-grained:
  edits of different fields never meet, and resolving one field's
  conflict never touches a sibling. An explicit clear is an empty
  tombstone, distinct from a field never written; a field some reader
  may be denied holds that tombstone from its row's birth, so a reader
  denied it never learns whether it was ever set (S8).
- An identifiable relation's edge is a row (`RelationId`) holding its
  endpoints in one two-field three-way aspect and each payload field in
  its own: a rewire and a payload edit merge apart, two concurrent
  rewires conflict. The graph edge follows that row as each commit seals
  (an action, a merge or a restore alike), so the two never disagree;
  a second edge on one pair of endpoints is refused, and deleting an
  endpoint deletes the rows of its edges.
- Unique keys and composite index aspects are projections the spine
  owns: tracked derived outputs of their source fields, never written by
  an action and never merged themselves. Every commit, merge,
  cherry-pick, revert and gesture adoption settles them from the fields
  it leaves, before the unique claims and indexes that read them move
  (each claim released before any is taken). Two branches each filling
  one part of an empty composite key merge into the claimed key, and
  editing an interval's two bounds, or two joined texts, on two branches
  merges without a conflict on the projection. A merge preview settles
  them the same way, storing nothing, so it reports a key the merge
  would duplicate as a law conflict. A preview answers its reader
  only from what that reader observes (S8): a key collision or producer
  refusal it reports needs the reader to see the key on the claiming row
  and on any row holding it (a hidden holder never hides a seen one), or
  the output aspect, and otherwise the merge alone refuses. A commit
  always stops on a required producer failure. Its writer receives the
  original diagnostic only when the same field observation check discloses
  the output row and every field of that aspect. A row restored
  by resolving a modify/delete conflict restores its fields, never its
  outputs, which the merge settles with every other key it moves. Its name,
  its references to home records and its edges to rows the merge keeps come
  back too, each identified edge with its own row, all judged as writes of
  the merge.
- An isolated aspect (a `partition_isolated` entity's references,
  sets of references included) names only entities placed in its row's
  partition, re-checked when a referenced entity moves partition and over
  every row when a branch reconciles the program's row rules.
- Each field has a `MergeLaw`: `ThreeWay` by default, `DeltaSum` for
  `Counter` fields, or `LastWriterWins`, `AdditiveSet` or `PreferRicher`.
  Worth-merge's Verus-proved `reconcile_field` decides every one of them
  against the common ancestor; the spine only reads each key's sides into
  the part its law reads.
- `why_merged` reads one field of a merge commit from its immutable parent
  snapshots and all maximal common ancestors. Publication and inspection
  share `MergeSides::resolve`, including manual escalation, `by_law` and
  `check_all_bases_agree`. When one base requires a law and another reaches
  the same outcome directly, the result names the law in either order.
  A conflict or an override of the automatic value identifies a manual
  resolution. A redundant choice equal to the automatic result is
  indistinguishable from it. Commit pages stay at v4 with no extra bytes.
- After a criss-cross a key is decided against every maximal common
  ancestor, and one they disagree on is a conflict. Two records of one name
  that differ only in the clock of its retirement are no conflict (Lean
  `CrissCross`).
- A merge fast-forwards exactly when the target is an ancestor of the
  source through either parent, by worth-merge's proved `merge_advance`
  over the verified merge bases, in previews and merges alike.
- `DisplayQuestion<Q>` prepares the worker input on the shown pin through
  a confined fresh producer. The host compares recorded observations
  between offers under the same subject and disclosure posture. A carried
  claim reattaches its witnesses and deadlines to the new offer. Changed
  inputs drop the obligation and cancel the worker. The signal pool
  checks the attempt on completion, and the host checks the exact pin and
  releases the answer under current authority at the deadline fence.
- Reviewed actions take a `ReviewedHead` from `Shown::head`. Current authority
  gates lookup of a keyed receipt scoped to the branch and reader. Matching
  requests replay before comparing the live head. A changed request conflicts.
  For a new key the home, branch, commit and movement generation must match
  at opening and again under the writer lock. A mismatch publishes nothing.
  `Shown::review_token` authenticates the durable history position and
  reader binding with the home's cursor key under a distinct domain.
  `OpsSessionExt::decode_reviewed_head` checks branch access, the tag, home,
  branch, principal and purpose. It permits an older revision so a retry
  can reach the keyed receipt. A history position alone carries no review.
- Stamps follow a Lamport merge clock: a merge commit's clock is one past
  both parents', so along one history a rewrite always moves a stamp and an
  equal stamp is an `O(1)` skip (Lean `FieldMergeClock`).
- An edit against a delete (`ModifyDelete`) resolves toward either side.
- Graph laws (`Cardinality`, `Acyclic`, `NoSelfEdge`, `UniqueEdge`,
  `OnDelete`, `Symmetric` and more) and declared invariants run again over
  the merged result. A
  merge that breaks a budget each side kept on its own is refused, and
  nothing lands.
- A measured floor checks the resolved candidate after field conflicts.
  Two forks that each spend 60 of the same 100 cannot land together.
  Picks, reverts, reapplied merges and gesture adoption check the target.
  A fast-forward reuses compatible coverage, while an unchecked source
  requires whole reconciliation. Personal undo and redo select the actual
  historical root and rule digest, even across activation.
- `preview_merge` computes the whole merge in memory over one root. It
  returns the conflicts and the landed rows and edges, and seals the plan as
  an `ApprovalDigest`. An entity and a branch contribution use the same
  `ApprovalProposal`, vote table and `ApprovalReadiness`. Exact proposals
  pin both heads. Source-pinned proposals pin the source, common ancestry,
  resolution inputs and ordered publication edits. A new target must still
  merge cleanly under its current policy and the current approver grants.
  Every source-exclusive author and replay origin participates in separation.
  A required proof commits to this proposal and its actor. The writer fences
  the deadline and spends any single-use nonce in the publication frame.
- A ref transaction has one optional history advance followed by ordered
  opens, closes, gesture links and sharing changes. The writer holds the
  participating branch lanes together and rechecks Home facts at the cut.
  Forking the opening head keeps an undo's abandoned future. Forking the
  landing takes the staged head, clock, reconciliation stamp and derived
  state. The commit hashes its own writes and effects. Publication rows,
  including tags that reference that commit and explicit review deletions,
  travel outside that hash in the same frame. Replay stages the same
  operations. An audit lists every ref edit in order under one stamp.
- `merge_branch` lands by compare-and-swap on that digest. It also checks
  `BranchProtection`: `forbid_merge_into`, and `require_distinct_approver`
  backed by an `Approval` the approver's own session mints.
- A reparent shows up in a merge as one owner edge removed and one added.

**Disclosure of a floor decision.** Integrity uses all members. Before
releasing a verdict to a writer, the spine checks access to the class
at its old and incoming placements using committed authority, including
equal writes and removals. A new owner created by the action uses creation
authority. A history landing needs source and destination admission.
A principal landing an unchecked source also needs the configured
program-transition right. A reviewer sees a floor refusal only for a class
disclosed on both contributing sides and at its proposed destination.
A hidden violation cannot block a visible one or authorize a landing.

**S8 non-interference.** Nothing a reader may not observe can change what
that reader observes. This covers row values, row counts, ordering, page
cursors, folds, diffs, merge previews and conflict reports, live frames and
wakes. `worth-authz` computes a per-field influence bit. Disclosure happens
before filtering, ordering and aggregation. A merge refuses, closed, whenever
an undisclosed row conflicts. The same closed refusal principle applies
when a catalog edit settles a required producer on a hidden design row.
The commit preserves the producer invariant and reports one generic read
denial, regardless of the producer name, reason or failure variant. The
writer must be able to observe the output at its original and proposed
placements to receive details. Permission to edit the linked input alone
does not suffice. The property is tested three ways: twin-world
suites in `worth-authz` and `worth-query-host` (`disclosure_twins`), the Lean
proof `FieldDisclosureNonInterference`, and `certify` in the DST court.

### Rows settled from several owners

A path row or a pair row has no owner and no grant of its own. The
`Witnesses` system cluster lists the authored rows behind it, and lists it
back under each of them. `worth-authz` intersects the reader's rights over
that list, each witness judged in its own scope, so one hidden witness hides
the row. A pair of settled rows is witnessed by the witnesses of both.

- **Finding is separate from deciding.** A join node per left row records a
  region of the right index over every owner. The callback is handed one
  pair. It has no probe, so it cannot report a third row.
- **Join regions belong to settlement.** A commit that crosses the region of
  another makes that one settle again on the newer head. The action does not
  run again and `Receipt::attempts()` does not move, unless something the
  action itself read has changed. No lane is held while it settles, so other
  commits to the branch go on; each that crosses it makes it settle once more.
  Two suppliers placing overlapping parts at
  once both land, and the pair exists. A prepared preview never rebases, so
  any commit since refuses its publication, whether or not it came near.
- **A receipt counts the writer's own outputs.** `Receipt::derived()` leaves
  out the work of settling path and pair rows and the keys of their indexes,
  which would tell of rows the
  writer may not see. `Diagnostics::path_stats` and `pair_stats` keep the
  exact counts for the operator.
- **A refusal is a row.** If a callback refuses, the pair settles undecided
  under its ordinary witnesses and the commit lands. Refusing the commit
  would tell its author that a part they may not see is there.
- **Two callbacks for two audiences.** `decide` reads open fields and settles
  whether the row exists. `detail` may also read fields under one policy, and
  its answer or its refusal is stored under that policy.
- **A page tells what it could not decide.** Each settled read returns the
  undecided rows this reader sees beside its hits, in the pairs, in the rows
  they were joined from and in the rows those were settled from in turn. A
  join on several fields reports only partners that agree on all of them.
- **A released projection is not a witness.** A callback may read a public
  projection along a declared link. Its value reaches every reader of the
  row, and nothing else about its owner's row does.

One bit is not hidden: a commit refused for spending its settlement budget
counted work on hidden rows too. The refusal names the ceiling and nothing
else. The Lean model `composition/witnessed_settlement` proves the rest under
the hypothesis that both twins settle within budget, and the
`witnessed_rows_dst` court compares each reader with a fresh home that holds
only what that reader may see.

### Placement of a disclosed row

`OpsSessionExt::replicated_row` (in `worth-query-ops`) admits one reader on the source through
`Core::open_view`. Placement requires the whole durable prefix to be shown,
the admitted root to still be current and a matching authenticated receipt.
One expiring grant binds that point, the reader and purpose, branch, row,
authority time, posture, peer channel, connection challenge and sequence.
The follower consumes the sequence before evaluation. Its grant exposes only
the named row through the pinned relational field disclosure. Secret-bearing
declarations stay local.

The source matches the buffered response to the request digest and checks
the current peer, session branch, principal, expiry and disclosure mark again.
Loss of eligibility, saturation, timeout or a changed mark leads to a fresh
local read under current rights. A closed source cannot release a response.
Placement has no principal-facing receipt, lag error, cursor or live wake.
The operator can compare follower executions with source releases.

## 6. Built for AI agents

The same properties that make WORTH safe for human teams make it safe for AI
agents, both when they write the code and when they act inside a running
application.

**One legible declaration.** A `WorthProgram` lists every entity, field
policy, ownership edge, `Writes<E>` set, invariant, query ability and branch
rule. An agent or an auditor inspects one typed declaration, not middleware
scattered across a codebase.

**Mechanical guardrails.** All of these are enforced by the compiler or the
spine, not by convention:

- `<Entity>View` + `AllOpen` turn a stricter field policy into compile errors
  at every whole read.
- `Writes<E>` turns an undeclared write into a compile error.
- `ProgramDecl::assemble` refuses invalid storage and governance
  declarations.
- The transition registry chooses incremental checks, whole reconciliation
  or personal ref selection. Only reconciled branches claim full coverage.

Generated code can be produced quickly because forgetting a check is not a
possible failure mode.

**Traceable by construction.**

- Every commit carries `CommitMeta`, readable through `commit_log` and
  `commit_info`.
- Derived values answer `why_changed`.
- Keyed writes return the original identities on replay.
- `certify` checks non-interference mechanically.

**Cheap, inert exploration.** An agent, or many agents in parallel, can
fork live state at `O(1)` cost. Speculative branches refuse effectful
actions and environment forks start inert, so exploring cannot send an
email or start a payment. Dead ends are discarded for free. A winning
branch lands through the same governed fence as a human change:
`preview_merge`, invariants, branch protection and distinct-approver
`Approval`.

## 7. Outside the core, by design

- **`packages/`** holds userland. Its only WORTH dependency is `worth`.
  The prelude assembles declarations and session operations. The open and ops
  modules expose startup and operator roles. Generated code resolves platform
  bindings through the hidden expansion module. Applications use the public
  facade and hold no unit lock. The host owns conflict review, approval and joint publication.
  `worth-workshop` is a whole purchase desk on the edge facades: passkey
  sign-in with step-up, PQ-signed ERP plugin jobs, monotonic signed
  webhooks, staged price review under a `MAIN` gate, and its plugin
  certified 12/12. When it needed a missing facade export, the export was
  added to the facade (`worth_sso::{MasterKey, SecretBinding}`,
  `PluginHost::audience`) rather than routed around the firewall.
  `fund-workbench` is a fund's risk desk. Its `FundProgram` settles
  ranked trades into named lots and cash entries, checks desk limits and
  prices portfolios with exact FX conversion. Its external `var_worker`
  runs deterministic Monte Carlo value at risk simulations and returns
  packed slices over HTTP. The Home meters answer admission for direct
  and staged jobs. Closing a period requires a reviewed risk signoff,
  two officer approvals, live quotes and intact hedge references.
- **`courts/`** holds tier-2 test crates: allocation-counting performance
  gates and the DST court. They install their own global allocator, so the
  core stays `#![forbid(unsafe_code)]`.
- **`worth-http`** owns HTTP/1.1, SSE and RFC 6455. `worth-net` is the binary
  edge. `worth-signal-wasm` is deferred.
- **`worth-sso`** is the identity edge. It signs subjects in, issues and
  rotates their tokens in an identity home, and admits the tokens at
  `worth-http`. No engine package depends on it.

### Serving a program

`WorthHttpRouter<P>` requires `P: Declares<Query, Q>` or `P: Declares<Action, A>` at each
mount. The embedding service checks credentials and origin in
`HttpAuthenticator::authenticate`, which reads the request headers and the
home's time and returns one `AuthenticatedCaller`. Its stable registration
key has at most 256 bytes. Its `purpose` may name what the credential acts
for; every session opened under that credential then acts for that purpose,
and a live stream is never shared across purposes. Its `expires_at` and
`session_id` bound one login without suspending the principal. The server
refuses the credential from its expiry on, and asks `is_session_active`
whether the login still stands. It requires both, and an active principal,
before each body chunk, before opening a session and before each stream
write. `worth-net` maps a peer's certificate to the same
`AuthenticatedCaller` and admits it by the same rules: its session and its
watch act for the caller's purpose, its lease never outlives `expires_at`,
and `WorthNetServer::judge_logins` answers for its login what
`is_session_active` does. A parked stream wakes exactly at its expiry, and at the instant
`standing_deadline` names, when the login may stop standing with no request
to prompt a check; a later answer after a refresh moves that wake. The
authenticator never registers users.

`worth-sso` supplies an authenticator for signed access tokens. A token is
signed twice over the same bytes, once with ML-DSA-65 and once with Ed25519,
and both signatures must verify. A forger therefore has to break both. The
header names the signing key and the algorithm. Under the default
`TokenPolicy::HybridPqOnly`, a token that names any other algorithm is
refused before its signature is checked. A home that must
accept classical tokens lists each algorithm in `InteropAllowed` and attaches
the matching public key to a ring key.

The ring holds one active key. `IdentityHome::rotate_signing_key` makes a
new key active and keeps the old one verifying, so tokens already issued stay
valid. `retire_signing_key` ends that overlap: the key admits no new request.
A stream it had already admitted runs until its token expires or its login is
revoked. Each decides in one home transaction against the durable ring, and
`HybridKeyRing` reads that ring from the home on every call, so every handle
on one home signs and verifies with the same keys.

`IdentityHome` keeps the ring, every sign-in and every grant in a home of its
own program. Its records are home records, so undo, checkout and reopen leave
them whole; each signing key's seeds are a sealed `SecretEnvelope` field.
A sign-in is a session family. `issue_session` or a single-use authorization
code (`issue_code`, `exchange_code`) begins one, with an access token for one
audience and a refresh token. `rotate_refresh` exchanges the family's
current refresh token for the next. Any earlier token presented again ends
the whole family and answers `TokenReuseDetected`; so does a code presented
twice. `logout` ends one family, `logout_everywhere` every family of a
subject, and `deactivate_subject` does both for good. `RevocationView`
answers from the home whether a family still admits, and the front door
closes the streams of a family it ends. Every spend-once fact (a used grant,
an ended family, a retired key, a sign-out) is a program nonce, so a restore
that applies later revocations keeps them though it rewinds the records, and
`revocation_epoch` only grows. `proofs/quint/sso/token_lifecycle.qnt` models
this lifecycle, and a trace from a real identity home replays through it.

`WorthSso::open` puts an identity home behind HTTP, and `WorthSso::mount`
serves it as protocol routes. The `/auth` routes are for the application's
own pages. Their POST bodies are `WorthBinaryValue` bytes, and a browser
sign-in is a `worth_sso` cookie limited to `/auth`, `HttpOnly`, `Secure` and
`SameSite=Strict`. A passkey (WebAuthn, ES256 or EdDSA) signs in or
registers against a challenge that lives five minutes and is answered once.
User verification is required unless the configuration lowers it, and a
`sign_count` that does not increase is refused. A recovery code signs in
once; a TOTP code (RFC 6238) is accepted once per time step. Every refusal
on `/auth` is the same empty 401, so a caller cannot tell an unknown
credential from a suspended subject or a spent challenge.

The OAuth routes make the home an OpenID Connect provider for registered
public clients using PKCE: discovery, JWKS, authorize, token, revoke and
RP-initiated logout. The scope a client asks for chooses the purpose of the
access token, and ID tokens are signed only with the hybrid key. Requests and
answers are strict JSON and form bodies. The token route refuses with one
fixed `invalid_grant` body, and the others with one fixed `invalid_request`.

`SsoStepUpAuthenticator` is the `FreshAuthenticator` behind a step-up
route. The browser asks `/auth/stepup/begin` for a nonce and signs a
challenge over the principal key, the intent digest, the canonical coverage
and that nonce with a passkey that requires user verification. The
assertion proves fresh authentication once, for that intent only.
`proofs/lean/SsoSoundness` proves that hybrid verification needs both
halves, that a token's purpose only narrows what its principal may do, that
a step-up assertion is single-use and bound to its intent, and that refusals
are indistinguishable. Rust tests replay its vectors.

A workload is a service principal of the identity home: a worker, a webhook
receiver, a plugin or another home's service. `register_workload` records its
`WorkloadSpec` (one purpose, one audience, a token lifetime of at most an
hour) and makes it a directory principal; `enroll_workload` does the same
idempotently, answering the registration it already holds and refusing
one made otherwise or revoked. Its credential is a public key or a
certificate fingerprint; no type holds a shared secret, and a compile-fail
case keeps it so. A workload signs an RFC 7523 client assertion with both
halves of its hybrid key and exchanges it at the token route as
`client_credentials`. The assertion is accepted once: its `jti` is spent as a
program nonce with the token it buys. `delegate` lets a workload act for a
user who consented, as an `on_behalf_of` claim. The delegation ends when the
user signs out everywhere or the workload is revoked. `revoke_workload` ends
it for good. A workload is one caller on both transports: its certificate
over `worth-net` names the same key and purpose as its token over HTTP
(`IdentityHome::workload_for_certificate`), and ends with the same login.

An App Home in another process learns revocations from the identity home
without asking it per request. Each ended session family and principal
sign-out writes an individual expiring `RevocationEntry` home record whose
expiry matches the lifetime of the tokens it ends; the Maintenance lane sweeps
expired entries automatically in bounded batches. `publish_watermark_pages`
(and `publish_watermark`) scans live `RevocationEntry` records via native
prefix scans, packs them into bounded signed `RevocationDelta` pages (each well
within `worth-net`'s 16 KiB frame cap, eliminating the single-row 12 KiB
`WindowFull` cliff), and writes all pages for the epoch into
`RevocationWatermark`. Periodic publishing is driven by a declared
`OpsDraftExt::schedule` heartbeat (the `worth-query-ops` extension trait on `Draft`) every `PUBLISH_INTERVAL` (10 s) plus a
commit-triggered schedule on revocation or key retirement, serviced by
`IdentityHome::worker()`. `net_server` serves each page over `worth-net` via
`watermark_stream()` (page 0) and `watermark_page_stream(page)`: a PQ-mTLS peer
is the registered, unrevoked workload whose certificate it presents, and only a
`Service` workload may follow the stream. The App Home feeds every frame to a
`FederatedRevocationCache` (`apply_frame` / `apply_page`), which verifies both
signatures on every page, stages multi-page epochs until all `0..page_count`
pages arrive (`missing_pages()`), and commits the full epoch atomically; it
refuses any page that fails either signature, names an unpinned or retired
signer, does not raise the epoch, mismatches the epoch header, or was issued
`max_staleness` ago or more. `SsoAuthenticator::federated_to_identity_home`
admits a token only while the cache is fresh. From the exact microsecond the
newest verified delta is `RevocationPolicy::max_staleness` old (30 s by
default), it refuses every token and closes every stream, through
`standing_deadline`, until a fresh delta arrives. A partition therefore fails
closed rather than open. The cache follows each token by its session and
expiry, so a stream stands only while the key that signed its token is
trusted, across a rotation in either arrival order. It judges expiry at the
later of its own clock and the newest delta's issue, because expiring
`RevocationEntry` records drop once the identity home's clock passes the tokens
they end: an App Home clock running behind cannot readmit them.
`RevocationHealth` reports the epoch, the lag and whether the cache has stopped
admitting. `proofs/quint/sso/token_lifecycle.qnt` checks this bus under
partition (`FailClosedOnStaleness`, `RevocationNeverForgotten`) and kills four
mutants, a trace from a real identity home and App Home replays through it, and
`courts/dst-court` drives random revocations, partitions, drops and corrupted
deltas against it.

Short-lived SSO ceremonies and grants (`Ceremony`, `AuthTx`, `FederatedTx`,
`OidcCode`, `CodeGrant`, `CookieGrant`) are declared expiring home records
reclaimed automatically by the Maintenance lane. SCIM deactivation suspends
bound applications synchronously inside governance before commit, while SCIM
reactivation enqueues a durable `ReconcileStanding` effect in the identity
commit and converges bound App Homes via idempotent `catch_up` on
`IdentityWorker`.

Not yet built: the embedding reactor driver that runs an App Home's
`WorthNetClient` and feeds `FederatedRevocationCache`. A restored identity home
is read only through `RestoredIdentity`, which does not publish, so the
revocation entries it rewinds are for inspection; resuming the bus from a
restore would first need entries rebuilt from the revocations the restore
applied.

The identity home is also the relying party of external OpenID providers
(`register_federation`). Their classical ID tokens are verified once, at the
`/auth/federation` routes, and exchanged for a native session, so App Homes
still admit only hybrid-signed tokens. A user is the principal
`idp:<provider>:sub:<sub>`; `FederatedSubject` is the only way to name one,
so an email claim cannot choose it. The callback is an `async_protocol_route`
that reaches providers through the embedding service's transport. One
`Signal::request` per issuer fetches discovery and keys for every waiting
sign-in, deferred `.at` the moment the keys age out, so the cache needs no
thread and moves only with the home's clock. A waiter releases the flight
table and sleeps until its attempt lands, its token stops or 30 seconds pass. Admission rechecks the
principal's standing under the lock SCIM deactivation takes, and
deactivation signs the principal out everywhere, so a sign-in that was
waiting on the provider while SCIM offboarded its user does not stand.
`mount_scim_routes` serves SCIM 2.0 to the provider's own workload; its
users and groups are the same principals and governance memberships the
sign-ins use.

`TlsConfig::post_quantum_only` refuses any client that cannot agree on
X25519MLKEM768 with AES-256-GCM. `TlsConfig::new` also accepts classical key
agreement, for browsers and tools that lack it.

One table maps each path to one kind of route, so a path cannot be reached
past a different admission rule. `protocol_route` mounts a GET, POST, PUT,
PATCH or DELETE endpoint that authenticates the message itself, such as a
signed webhook, an identity protocol exchange or a SCIM resource. Each method
at a path has its own handler, and only POST, PUT and PATCH carry a body. A
path may end in one `/*` segment, which matches exactly one non-empty last
segment; an exact path wins over it. Other routes answer GET and POST only.
It receives the request head, the exact body bytes and the home's time. Its own limit can lower `max_body_bytes` but not
raise it. It is given no session, and the generated client contract does not
describe it. `async_protocol_route` mounts the same endpoint for a handler
that may block, such as one that calls another service. The handler also
receives a `CancellationToken`. The reactor serves its other connections
while a small pool of threads runs such handlers. An answer is due within
`read_timeout` of the whole request, including any wait for a thread. At
that instant, or when the peer leaves, the connection closes without a reply
and the token reads as stopped. A late answer is dropped. A handler that
panics costs its own connection a `500`. Each one counts against
`max_concurrent_requests` until it returns, so it must check its token
between blocking calls.

GET returns a JSON object with `rows` and `next_cursor`. The last page
has a null cursor. Send the signed, unpadded base64url value as `cursor` on
the same query with the same `params` (unpadded base64url JSON). Each
page checks disclosure again. A `limit` from 1 through 1000 can narrow
the declared page size (100 by default). Invalid or foreign cursors and
invalid limits return HTTP 400. An explicit `expose` block in `program!` selects the HTTP
surface. Its read routes serve GET, SSE and WebSocket subscriptions.
The host holds the admitted page. The transport encodes frames and
retains the reset and delta bytes needed for lagging peers.

The ETag carries the read selector and a MAC over the principal, purpose,
selector, canonical disclosed rows and continuation. It carries no commit
position. A write with `If-Match` repeats that page in each transaction
attempt. Reviewed writes require the header. POST binds keyed retries
to the caller, route, action, subject, input and precondition. Step-up
intents bind the canonical action inputs. Quorum requests carry their
payload and digest across workers, which re-plan before voting or
executing. Only the home records votes.

The HTTP refusal boundary formats reader-visible producer evidence
through the declared refusal type. Hidden and missing rows yield the
same `NOT_AVAILABLE` problem. Wire pins, OpenAPI and TypeScript all
derive from the mounted declarations.

A blob mount selects a branch, entity and declared field. The edge signs
the host staging ticket together with those coordinates, the route,
action and principal. The host verifies custody on resume and attachment.
Fixed-length and chunked bodies share one decoder. Multipart holds only a
bounded part head or candidate delimiter and passes file slices directly
to the host writer. An unfinished form aborts on drop. A resumable writer
parks its durable prefix. A download opens through disclosure before
evaluating validators or ranges. Its ETag derives from the pinned content
digest. The outbound packet owns the reader and request permit through
the final write, including a partially written TLS record.

Protected mounts seal and rotate through declared actions. Reveal spends
a fresh single-use proof in the host before decryption. A reusable policy
cannot release plaintext. The edge keeps canonical secret bytes in
zeroizing buffers and never sends them through the JSON or live codecs.

Use `Accept: text/event-stream` for SSE, or upgrade `/ws` and send
`Subscribe` or `Resume` for one live mount. Unsubscribe before changing
mounts. WorthBin v1 carries a version byte, a type byte and a canonical
MessagePack payload (raw bytes for the reserved blob variant), capped at
1 MiB. Text clients can subscribe using JSON. Actions require binary frames.
The host shares one watch per audience. The relational layer routes through each
query's predicate and footprint, then credits only matching windows. The edge shares
encoded resets and sparse changes across equivalent subscribers. A resumed
cursor matching the disclosed page receives `UpToDate`.

`Reactor::serve` feeds `Reactor::step` from a mio listener with unbuffered
TLS 1.3 and AWS-LC. Its bounded accept loop, also available for socket
handoff through `Reactor::accept_ready`, isolates failed accepts and
registrations. One reactor owns its slab and shared scratch space.
Each socket gets up to 128 KiB of input and 128 KiB of output per poll.
All reads and pipelined requests on that socket share a budget of one
resumed chunk verification per turn. The poller includes sockets that
yielded in the next turn even without a new readiness edge.
When `Progress::needs_step` is true, call `Reactor::step` again without
waiting for I/O. Every handler runs on the reactor thread except those
mounted with `async_protocol_route`.
Multiple reactors can share the server's admission limits. Dirty callbacks
wake the poller, which also waits for the earliest posture, pacing, read,
write, keepalive or pending-answer deadline.

The parked-subscriber test charges the connection slab and retained Rust
allocations. A one-row page of a reader who shares a watch parks within 3 KiB.
A 16-row page there parks within 3.2 KiB, and a reader with a watch of its own
within 4.2 KiB. Each page keeps its own footprint and index posting, so a
commit it does not read never evaluates it. These limits exclude native
AWS-LC allocations and allocator overhead. Measure process RSS separately with warmed connections
before sizing a deployment.

A slow peer resynchronizes from a reset or disconnects. Each live write checks
`LiveDelivery` against the watch's adopted posture and the authority clock.
The engine publishes each authority change and the affected watches' new
postures under the same lock. It runs wake callbacks after releasing the
locks. Hidden relation edits leave delivery deadlines unchanged.
Unsubscribing or draining preserves started frames and action answers
while authorized. During drain, loss of standing or authority replaces
an unsent WebSocket close code `1001` with `4003`.
Terminal frames share the queue's byte and frame limits. Revocation purges
unsent frames. If a partial frame or encrypted record prevents a clean
close, the reactor drops the connection immediately. Call `shutdown` from
the owner while reactors continue driving admitted requests. A timeout
leaves the home open for a later drain attempt.

### WAL shipping on the existing reactor

`serve_replica` registers a dedicated binary stream. The TLS mapper must
resolve the pinned destination certificate to an active principal with
branch entry and the program's declared `replicate` right on the member's
Home scope. The follower also checks the source leaf. Two random challenges
derive a fresh connection identity. Each direction uses a separate AWS-LC
AES-256-GCM key. The authenticated data binds the protocol version, purpose,
channel, direction, monotone sequence, message type, handle, offset, final
bit and payload length. Global positions and recovery bytes stay inside
the ciphertext.

One peer has one transfer and one fragment credit. `ReplicaRoutingPolicy`
bounds pending row requests per active connection (eight by default).
The source sends grants in sequence order. Each authenticated reply names
its request digest and can complete independently, in any order. Each read
has its own grant expiry (two seconds by default), wait timeout (500 ms)
and source release check. Saturation, timeout and lost placement reopen
the read locally. Reset and disconnect discard outstanding requests.
Each turn emits at most one 16 KiB frame. The terminal control
slot displaces queued data on revocation or expiry. A receipt follows durable
import and publication. Only a source-authenticated resume token can move
the source's routing point. A peer with nothing owed sleeps until a
publication moves the log lane, its ping is due or a refused base is due for
another try. An extension that loses a race for the archive manifest is
therefore offered again at the next publication or ping at the latest, ten
seconds on. The stream shares the mio reactor with ordinary
subscriptions and never installs a projection or a permanent retention hold.
Each Store packet carries at most 32 MiB. Larger checkpoints and extensions
travel in 16 MiB parts. Each peer applies its own replica recovery limits
to a checkpoint or a record's dependencies. The defaults are 32,768
inventory entries, 1 GiB of physical bytes and 1 GiB of logical bytes.
The WAL protocol separately bounds each commit at 1 GiB. A receiver replies
to a blob inventory in bitmap windows of up to 4 KiB each, bound to the
same point and inventory digest. Only the complete transfer advances the
durable point.

### Binary projections

Slot 15 imports the slab reactor, typed live source and WorthBin codec from
slot 14 with the HTTP feature disabled. Both edges use the same host
`LiveStreamController` and continuous disclosure fence. A binary subscription
uses the query name and parameter bytes. Its visible row handles and delivery
counter carry no database position. Fresh handles use the named branch,
committing principal, table and disclosure scope. Gestures inherit the
parent's name. Hidden commits and branch numbers supply no ordering
information. Rows alike under the query's declared keys keep the order
the peer received them in, and newcomers follow by their selected values. Each
length-prefixed frame fits a 16 KiB TLS plaintext record. The queue holds one coalescing live frame, an ack and
up to six blob chunks. Control replaces the queue on withdrawal or revocation.
A partially encrypted or written data record forces an immediate disconnect
on revocation, because the TLS record sequence cannot skip it.

Both endpoints require TLS 1.3, X25519MLKEM768, AES-256-GCM and ALPN
`worth/1`. After mutual verification the server maps the leaf certificate
to a directory key and requires active standing. Rustls retains the peer
chain. To bound parked memory, chain DER plus its slice descriptors and the
directory key must fit 896 bytes. The key may be 1 to 256 bytes.
The server hands the completed unbuffered handshake to rustls's kernel
connection API. Rustls manages key updates and provides the negotiated
AWS-LC record cipher. The server creates its cipher context per record,
enforces the suite's record limit and closes on invalid input.

An Ed25519 signature binds the client certificate, query, parameters,
disclosed page, sequence and lease expiry. The lease lasts at most 30
seconds and ends at an earlier authority boundary. Resume always reopens
the current authorized projection. An unexpired matching cursor receives
`UpToDate`. Other cursors receive a fresh `Reset`.
