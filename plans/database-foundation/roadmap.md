# Database Foundation Roadmap

Make Store the durable foundation for Relational and the production application
host. Preserve the [Store vision](../worth-store/worth_store_vision.md):
canonical commits, structural deltas, branch history, lineage, schema evolution
and retention remain meaningful across crashes and restarts.
Milestones are verification boundaries, not sequential build phases.
Implementation may proceed across several milestones at once. A milestone
closes when the crash-consistency oracle and its completion requirements cover
its behavior on the final code. Milestone 3 makes the supported application
runtime durable: every owner recovers through the host-opened home and
continues working. Milestone 4 makes the database suitable for sustained use
with data larger than memory and closes this roadmap.

The shared requirements apply to every milestone. The crash-consistency oracle
comes first, because it decides whether the implementation it judges is
correct.

## Shared requirements

**Canonical artifact ownership**

- Relational's canonical commit envelope is the durable semantic authority for
  graph commits. Store persists the envelope Relational produces. It does not
  define a parallel envelope, a second codec or its own reading of commit
  meaning.
- Relational owns the envelope's format, versioning and readmission. Bytes
  Store recovers become authority only after Relational readmits them under the
  schema boundary they record.
- Store owns what it adds: journal ordering, physical placement, the binding
  between a commit and its selected physical state, integrity and checkpoint
  coverage.
- World, Query and Signal follow the same rule for the facts they persist
  through Store. Each owner defines and readmits its own durable artifacts.
- Store tests may use a narrow payload only for purely physical claims such as
  byte integrity, allocation or journal ordering. Semantic publication and
  recovery claims use real owner artifacts.

**One durable lifecycle owner**

- One component owns the durable commit decision and recovery sequencing for
  an application home: when a commit becomes durable, the order in which owners
  recover and when service may begin. Owners never coordinate durability with
  each other directly.
- Applications open a home through one Query host call. They never construct,
  open or synchronize a Store runtime themselves.
- The Store vision's durable mode places this ownership in Store, with the
  runtime inside it. Milestone 3's host-opened composition places the Query
  host on top. Milestone 1 records which component owns open, commit and
  recovery sequencing, and how the other reaches it, before implementation
  depends on either. The first implementation must not decide this implicitly.

**Crash-consistency oracle**

- Build a differential crash harness before the durable implementation it
  judges. Each milestone extends its coverage; no milestone closes on
  hand-picked crash points alone.
- The reference is the memory-only runtime executing the same operation
  sequence, and its committed history is the expected result. The oracle
  disputes persistence and recovery, not graph or application semantics, so
  sharing the semantic engine does not make it self-certifying.
- Interrupt at every durable I/O boundary an operation crosses, including each
  write, flush, rename and checkpoint step. After recovery, observed state must
  equal the reference state at a committed prefix containing every
  acknowledged commit.
- Retries after recovery resolve to original occurrences. An unresolved
  submission stays unresolved until its owner establishes its fate. Recovery
  never manufactures a committed receipt or repeats an effect.
- Interrupt recovery itself. A second or third crash must reach the same
  conclusion as the first.
- Interrupt at a media boundary for breadth, and kill real processes on real
  filesystem media for the durability claim. A substituted media adapter
  narrows what a run can claim; it does not replace the filesystem lane.
- Generate seeded, reproducible operation sequences alongside the fixed
  journeys. A failing seed must reproduce deterministically.
- Interruption controls follow the owning workspace's control rules and add no
  new Cargo features. Outside Store they are `cfg(test)` hooks or sealed owned
  handles; Store uses its existing certification fault authority under its
  one-build exemption. They must not change production semantics or
  composition.
- Run cheap seeds in focused lanes and broad campaigns in scheduled lanes with
  stated resource budgets. The harness is ordinary test infrastructure, not a
  proof ledger.

## Milestone 1: Canonical durable commits

Store can durably publish and recover a complete semantic commit. This is the
durability boundary consumed by Relational, rather than an application result
or a replacement for semantic transaction validation.

Specification: [Milestone 1](milestone-1.md).

### Requirements

**Canonical artifacts and their physical representation**

- Persist Relational's canonical commit envelope, its structural deltas and
  the selected successor as Relational produced them, together with their
  stable identities and schema/format versions.
- Preserve explicit parent ordering, lineage and schema-boundary references.
  Durable representation must retain the meaning needed for later history,
  reconstruction and replication.
- Bind the selected physical state to the canonical commit that produced it.
  A root address or a successful physical write cannot stand in for that
  semantic association.
- Keep indexes, materialized snapshots and physical read layouts
  reconstructible from surviving canonical coverage. A layout optimization
  must not silently become the only representation of truth.
- Validate integrity and format at the appropriate physical and semantic
  boundaries. Checksums establish byte integrity; they do not establish
  semantic authority, tenant admission or application success.

**Durable publication and outcome resolution**

- Support one commit's complete batch through the existing physical media,
  allocation, WAL, integrity, checkpoint and publication owners.
- Establish one durable decision for that commit. A crash cannot select some
  changes from the predecessor and others from the successor.
- Associate every potentially effectful submission with a stable attempt and
  resolvable fate before its effects can become orphaned.
- Distinguish completed, proven-no-effect, in-progress and indeterminate
  outcomes. Losing observation of a submission must not make it safe to repeat.
- Acknowledgment must meet the qualified backend's durability contract. An
  interrupted or failed durability barrier cannot be reported as success.
- Allocation, cancellation and deadline failures must retain the actual effect
  posture. A refusal before effects must leave no semantic commit; a failure
  after possible effects must preserve recovery.

**Recovery and checkpoint coverage**

- Recover a store killed before its first checkpoint as well as one killed
  above a completed checkpoint.
- Distinguish an absent checkpoint from an unreadable, corrupted or
  incompatible checkpoint. Damaged existing data must not be treated as an
  empty home.
- Select a coherent checkpoint and its admitted journal tail. Recovery must
  preserve the relationship among canonical artifacts, selected state and
  submission fates.
- Bound ordinary recovery by checkpoint coverage and the admitted subsequent
  journal, rather than replaying the complete application history.
- Preserve unresolved submissions across a second crash during recovery.
  Reopening repeatedly must not change the conclusion or repeat an effect.
- Retain canonical coverage required for recovery before allowing covered
  journal or storage to be reclaimed.

**Access and storage growth**

- Support point and bounded range access needed to retrieve canonical
  artifacts and selected committed state.
- Persist changes at their honest physical granule. A local update must not
  require rewriting the complete database or acknowledging every changed node
  as a separate semantic commit.
- Support immutable data sharing and values larger than one physical page.
  Large values must have bounded read/write access rather than requiring one
  contiguous allocation.
- Preserve existing protection of selected roots and reader-visible bytes
  while checkpoints or physical maintenance proceed.
- Settle the reference and allocation identities required for later branch
  sharing and reclamation without requiring those complete user journeys here.

### Completion requirements

Real filesystem interruption tests must distinguish the prior complete commit,
the new complete commit and an unresolved submission. They must cover the
first-checkpoint boundary, durable publication before acknowledgment, and a
second interruption during recovery.

Recovered artifacts must agree with selected state through observations that
can expose an incorrect binding. Unsupported or damaged artifacts must refuse
before serving. A caller must be able to resolve a prior submission without
submitting its effect again.

Publication and recovery claims use real Relational canonical envelopes. The
crash-consistency oracle runs against single-commit publication, the
first-checkpoint boundary and interrupted recovery. The lifecycle-ownership
decision is recorded before Milestone 2 or 3 code depends on it.

## Milestone 2: Relational cutover to Store

Completed 2026-10-28. See the [closeout evidence](milestone-2.md#closeout-2026-10-28).

Relational uses Store for durable committed state while retaining graph
meaning, transaction validation, identity and MVCC. Its ordinary transactions
and reads use this integration directly.

### Requirements

**Transaction semantics**

- Connect ordinary prepared Relational transactions to Store's durable commit
  boundary. Preparation continues to validate the transaction against its
  exact admitted basis and declared invariants.
- Preserve entity/relation identity, aspect semantics, relation integrity,
  unique-field enforcement, savepoints and canonical change emission.
- Preserve stale-candidate and conflicting-write refusals. Reopening or
  introducing storage must not turn a previously prepared candidate into
  authority over a different head.
- Carry storage failures through the existing typed transaction outcomes.
  Reads or validation cannot silently skip unavailable data and approve an
  incomplete transaction.
- Keep pre-effect denial distinct from a commit whose durable publication
  occurred but whose live installation or settlement is unfinished.
- Recover that latter commit through its original identity. Do not roll back
  its meaning, issue a replacement commit or re-execute a mutation handler.

**Durable graph state**

- Persist records, relations, endpoints, aspects and values needed to recover
  the supported graph exactly.
- Preserve schema images, aspect contracts, symbols and the schema boundary
  under which each retained canonical commit is interpreted.
- Preserve canonical commit history, ancestry, lineage and the selected
  branch state. Reconstructed state must remain inspectable through
  Relational's normal semantic surfaces.
- Persist the identity allocation facts needed to prevent aliasing: generation
  high-water marks, allocation frontiers and any outstanding reservations
  whose loss would permit unsafe reuse.
- Preserve the binding between committed data and indexes required for
  correctness. Rebuildable indexes retain their derived classification and
  explicit unavailable/rebuild behavior.
- Persist pending publication or settlement facts needed to finish a
  supported transaction after a crash.

**Owner reconstruction**

- Recover the original logical record and commit identities through the
  corresponding owner. Process-local capability values are not durable
  authority.
- Issue fresh live owner capabilities after open. Handles retained from the
  previous incarnation must not authorize reads or writes against the new one.
- Continue allocation and publication from safe recovered frontiers.
  Deletion, abandoned preparation and process death must not cause identity
  values to be reused incorrectly.
- Reject incompatible schema or canonical material before admitting service.
  Recovery cannot reinterpret old values under a different meaning.

**Read and working-state integration**

- Introduce the production storage access required by the supported graph,
  including fallible reads of committed data.
- Preserve immutable observations and exact-basis reads while later
  transactions commit.
- Support cold access and guarded native working state without a second
  independently authoritative heap database.
- Do not make every commit or reopen materialize all records or all history.
  Broader cold-query and working-set coverage is completed in Milestone 4.
- Preserve current issued/context partition placement and record identity.
  Residency changes must not relocate semantic identities.

**Cutover**

- Replace Relational's segmented-filesystem log, checkpoint storage and
  recovery path with Store. Keep the canonical envelope codec and readmission:
  they define the artifact Store persists.
- Carry Relational's existing durability contract tests forward as oracle
  cases where their behavior still applies. Delete tests that only exercise
  the retired storage.
- Remove obsolete filesystem implementations, configuration and examples as
  their callers cut over. There must be one supported durable publication
  and recovery path for the converted runtime.
- Preserve explicit memory-only execution and its semantic guarantees.
  Memory-only tests do not qualify filesystem durability.
- Update Relational's public durability and owner-component guidance to
  explain commitment, recovery and typed failure behavior.

### Completion requirements

An ordinary transaction must survive process death and fresh reconstruction
with exact records, identities, schema and canonical history. Cover both a
crash before commitment and one after durable publication but before live
installation or settlement.

Recovered state must support another ordinary edit and safe allocation.
Retained observations must remain stable across later commits. A stale
candidate, unavailable required read or invalid transaction must not publish.
The retired filesystem path must no longer be an alternative durable engine.

The oracle runs generated Relational transaction sequences, including the
supported branch and schema operations, against the memory-only reference.

## Milestone 3: Durable application runtime

A file-backed application opened through the normal Query host survives
process death with every supported runtime owner intact. After restart it
returns original results for lost responses, and its recovered owners continue
working rather than merely display saved data: graph state, application
occurrences, Signal definitions, programs, workflows and their obligations,
external custody and corrections.

Milestone 3 is delivered in numbered phases, specified in
[milestone-3.md](milestone-3.md), through a happy track (H3–H10: everything works
across graceful close and reopen) and a cleanup track (C1–C5: crash and fault
recovery, cost bounds and certification). Until the work that supports a state
family lands, operations that would create it refuse before their first effect,
and opening a home that holds it refuses before serving.

**Status (2026-11-20).** Phases 1–2 and the whole happy track (H3–H10) are on
master; PR #240 made master green at `8a75a9bcfb` on 2026-11-19. The cleanup
track has started: C1 (crash core) is in progress on `m3/cleanup-c1`, and C2–C5
have not started. Crash recovery is not yet certified, so the decisive journey
below is not yet met. Details: [cleanup track status](milestone-3.md#cleanup-track-status).

### Requirements

**Application home and lifecycle**

- Open and recover the durable application through the production host using
  one Store instance and the existing semantic owners.
- Initialize only a demonstrably new home. An existing home must be admitted
  and recovered before exposing application service.
- Prevent competing writable opens from independently acknowledging writes to
  one home. A previous owner's capabilities must remain fenced after reopen.
- Supply the installed program, application build identity, trusted runtime
  services and actual execution authority through the ordinary host path.
- Refuse an incompatible program, unsupported durable state family or
  incomplete recovery before exposing a partially resumed application.
- Make durable acknowledgment independent of orderly close. Close must stop
  admission and deal with accepted work without changing the meaning of
  previously acknowledged results.
- A refused close must retain a usable application or explicit recovery
  posture. It cannot silently seal a runtime that the caller was told remains
  open.

**Application occurrence and history**

- Persist World product identity, branch identity/head, canonical application
  occurrence and the association with its component commits.
- Preserve the distinction between a completed Relational commit and a
  completed application publication.
- Recover the exact original occurrence, including the identity and semantic
  result facts needed by ordinary receipt and history APIs.
- Reissue live access through fresh owner admission. Recovery must not
  pretend an old process's capability or pointer is still valid.
- Retain mandatory recovery associations independently of caller-held
  handles and response delivery.

**Idempotency and original-result recovery**

- Persist the idempotency key's intent, scope, branch affinity and original
  outcome association through the owning semantic contracts.
- Retry after response loss must resolve the original application occurrence,
  rather than return only its graph row or a new receipt for a repeated edit.
- A completed occurrence cannot depend on a receipt cache in the original
  process to answer an admitted retry.
- Reuse with changed intent or foreign affinity must be rejected under the
  existing idempotency contract.
- Concurrent or repeated retries must not create another committed occurrence
  for the same admitted intent/key.
- Define result-retention behavior. Optional expired result material may be
  unavailable, but expiry must not turn a performed operation into permission
  to execute it again.

**Interrupted application publication**

- Recover pending settlement and unpublished owner custody created by the
  supported operation, including crashes after an owner effect but before
  product movement.
- Preserve existing partial and indeterminate outcomes. Physical root
  publication does not, by itself, establish composite application success.
- Resolve interrupted associations through the existing owners; do not add a
  competing transaction coordinator, idempotency table or recovery authority.
- An attempt with proven no effect may execute once on retry. An unresolved
  effect must retain its recovery posture until its fate is established.
- Limit operation support honestly while the phases land. Effect combinations
  a landed phase does not yet support must refuse before their first effect,
  and opening a home with unsupported mandatory obligations must refuse before
  serving.

**Public workflow**

- Provide one ordinary home-opening path through the Query host. Applications
  must not manage or synchronize a separate Store runtime themselves.
- Replace superseded open/checkpoint-transport entry paths as their callers
  cut over while preserving supported program adoption.
- Update the application guide, capability index, host documentation and
  executable examples so the durable workflow is discoverable from the
  normal entry points.
- Explain commitment, retry, close, unsupported homes and recovery at the
  caller's level without requiring physical storage knowledge.

**Signal and mixed-owner publication**

- Persist and reconstruct Signal authored definitions, branch state and the
  original-owner facts needed to continue editing and evaluation.
- Keep authored source separate from derived results and runtime scheduling
  state. Derived values cannot become an authoritative replacement for lost
  definitions.
- Recover mixed Relational/Signal publication at the actual owner boundaries.
  A crash between effects must preserve which owners acted and whether the
  product head moved.
- Preserve pending settlement and unpublished owner recovery under their
  existing owners. Cancellation or caller abandonment cannot erase performed
  effects.
- Recover World branches, canonical composite history, retained owner
  associations and safe identity issuer frontiers across repeated restarts.

**Programs and long-running application work**

- Persist the application program revision and support lifecycle associated
  with each retained branch and occurrence.
- Resume program adoption and its recovery obligations under the existing
  admission and migration contracts.
- Preserve workflows, their progression, required approvals and the obligations
  needed to resume after process death.
- Persist mandatory in-flight work even when clean close would have refused
  it. Reacquire process resources through fresh authority instead of reviving
  expired handles.
- Resume or explicitly terminate conditional work and managed recovery
  according to their existing lifecycle contracts; loss of process memory is
  not an implicit successful completion.

**Dispatch, inbound results and external custody**

- Preserve dispatch outbox entries, correlation, idempotency associations,
  inbound receipts and terminal lookup needed by supported external work.
- Recover completion and transport custody independently of the caller that
  initiated the operation.
- A crash after dispatch but before recording the response must retain an
  indeterminate external posture until the original owner resolves it.
- Do not repeat an externally completed effect merely because its local
  response was lost. Do not claim remote exactly-once behavior beyond the
  external owner's admitted contract.
- Recover acknowledgments, duplicate deliveries and required follow-up work
  without changing the identity of the original logical effect.
- Keep unknown external effects distinct from proven no effect, compensation
  and completed work.

**Correction and continued original-owner editing**

- Preserve 9.18 correction occurrences, alternatives, causal links and
  retained original meaning under their retention and disclosure contracts.
- Recover native authored ownership material, including membership and
  incident relation facts required to continue the original owner's work.
- Preserve the distinction between authored correction and required derived
  settlement, including recovery when only one has completed.
- After reopen, support a dependency edit followed by original-owner
  advancement. Reconstruction cannot replace the owner or silently create a
  new authoritative object to make the edit succeed.
- Preserve divergent-branch correction meaning and the selected lineage.
  Recovery must not consume or substitute an alternative from another branch.
- Return typed unavailability when optional correction material has expired;
  do not guess an inverse or reinterpret retained bytes.

**Build identity and derived recovery**

- Preserve authored source and references when the application build identity
  changes. Mark incompatible derived outputs stale under their existing reuse
  contracts.
- Recover or regenerate derived material through the normal demand,
  dependency, invalidation and settlement owners.
- Destroying derived caches or durable materializations must not lose
  authored truth, canonical history or mandatory custody.
- Do not eagerly regenerate every output merely because the application
  opened. Required-output and active-demand obligations retain their actual
  execution and failure semantics.
- Same-build reuse must preserve ordinary equivalence and ownership checks;
  persistence does not grant unconditional reuse.

**Complete public cutover**

- Audit production-owned state by its survival requirement: authored truth,
  mandatory obligations, optional retained material, derived state or
  process-local resources.
- Remove remaining competing durable publication/recovery paths and correct
  capability claims that overstate what reopening resumes.
- Preserve the declared contract of the explicit memory-only mode while keeping
  its evidence distinct from durable mode. Application-owned checkpoint
  transport is retired; the host-opened home is the only durable path.
- Update the ordinary application, workflow, external recovery and correction
  guides with supported restart behavior, failures and valid next actions.
  Executable examples must use the public host and its real owners.

### Completion requirements

The decisive journey starts at the real production host on filesystem media:

1. Perform an ordinary mutation with an idempotency key.
2. Let it durably complete, lose its response, then kill the process without
   closing it.
3. Reopen the same home in a fresh process and retry the same request.
4. Return the original occurrence and exact branch state without invoking
   the mutation again or producing a duplicate domain effect.

The oracle then runs generated host operation sequences with idempotency keys
and response loss, interrupting at every durable boundary. These include
before commitment, after durable publication, between owner effects and
product movement, and before response delivery. Check the distinct
no-effect, committed and unresolved outcomes rather than expecting a committed
receipt for an attempt that never committed.

The journey must work on both sides of the first checkpoint. It must reject
changed-intent retries, competing writable ownership and stale capabilities,
and recovered service must support a subsequent ordinary mutation.

The same host journey extends to mixed-owner publication, a deferred
settlement, a workflow mid-run, ambiguous external completion and correction
on a divergent branch. The oracle runs generated sequences mixing these
operations, interrupting at every durable boundary and reopening in a fresh
process.

Recover original occurrences and custody without repeating performed effects.
Then edit a dependency and advance the original owner. Discarded derived state
and a changed application build identity are oracle dimensions, not single
cases; authored meaning, references and mandatory obligations must remain
correct under both.

Milestone 3 closes the runtime database cutover. Advanced replication,
backup/PITR, security lifecycle, bulk ingest and broader platform qualification
remain separate work; their owners and return triggers are recorded in
[deferred work](../deferred-work.md#worth-store).

## Milestone 4: Database scale, branches and sustained operation

The durable database supports branching, historical access and repeated use
with data larger than memory. This is the sustained-use gate for the owner
set supported by Milestone 3.

Milestone 4 is delivered in phases M4.0–M4.7, specified in
[milestone-4.md](milestone-4.md).

**Status (2026-11-28).** Phases M4.0–M4.6 are on master: formal tooling and the
DX spike (M4.0, PR #383); O(1) whole-Home pins and the durable Relational branch
lifecycle (M4.1, #389); real-allocation working-set eviction and Home
`ResidencyBudget` wiring (M4.2, #401 and #414); the `CHK24`/`REG8` cutover with
chunked placement, cold readers and paged reopen (M4.3, #416, #425, #431, #434,
#441 and #468); retained-basis historical cursors (M4.4, #514); writeback-fenced
reclamation with `ExtentAllocationGeneration` and the bounded reclaim planner
(M4.5, #432 and #437); and the composed TLA+ model, the seeded S1–S10 suite with
production TLC traces, mutant kills and 10x scaling (M4.6, #439 and #538).
M4.7 closes the milestone: operational guidance in
[Use an Application Home](../../docs/application-home.md),
[How WORTH works](../../docs/how-it-works.md#151-store-durable-physical-survival)
and the [Capability Index](../../docs/capability-index.md); the §10
real-consumer acceptance courts (Daymark, Bank World, WORTH CAD and the
Semantic Git consumers) in `worth-store-court-application` module
`consumer_acceptance`; the DX reference
(`docs/dx-reference/store_m4_scale_and_branches.rs`) certified against the real
crates; and the four-layer formal gate: Lean (`proofs/lean/store_m4`), the three
Verus kernels (`PinTableKernel`, `reclamation_plan_validator`,
`allocation_generation_guard`), TLA+ (`StoreM4ScaleReclaim`), and the
`store_m4_dst` S1–S10 scenarios with TLC trace validation. M4.7 also fixed
idempotent retry after history retirement: Relational settlement repair now
reads a settled commit's receipt from its index instead of the envelope body
that retirement releases.

M4.7b closed the operator-report gap: `RelationalStorageUnavailable` now
carries its own report, and every wrapper forwards it, so Relational
`MemoryExhausted` reports `Retry(AfterBackoff)` with `DenialClass::Exhausted`,
exactly as a historical read's `MemoryExhausted`; damage, integrity and
missing-member causes still `Escalate` (Bank World asserts it on a real
saturation). Directory-Home `frontier_retention()` and the bounded
`ValueReader` (`worth_relational::facade::storage`) are public in release
builds, and the release-graph fences cover both. The Daymark court runs under a
96 KiB head budget.

M4.8a slice 1 narrowed Gap 1 (branch retirement and history pruning return
disk space):

- Every tail-page copy (an ordinary inline append, like a rewrite) supersedes
  its predecessor segment generation. Before M4.8a nothing charged it, so
  every inline append left a 16 KiB generation file behind for the life of the
  Home. Each root advance now notes the step in O(1); the bounded reclaim pass
  charges the generation once the current root's membership no longer names
  it, under the same reach windows as rewrite sources, and reopen rediscovers
  the same steps from the root chain.
- Every completed Home checkpoint runs bounded reclaim passes (cancellation
  and deadline respected, protected artifacts stay charged), so neither courts
  nor applications reach into Store to compact or reclaim. One covering Store
  checkpoint serves a whole pass, and an extent whose release would consume the
  arena allocator's batch headroom is deferred instead of blocking the pass.
- The §10 courts measure segment bytes before retirement and after one
  ordinary Home checkpoint with no Store reach-in. Daymark (about 96 KiB
  returned), Bank World and `consumer_acceptance::space_return` (16 KiB each;
  the latter under an `Expiring` pin with a nested grandchild lease, a live
  sibling and a retained audit basis, then a crash and reopen) shrink strictly.
  The Semantic Git draft retirements do not (no change to one page of growth).

M4.8a slice 2 closes Gap 1 for sealed data: a retired branch's sealed records,
pages and extents, and replaced checkpoint values, return their disk space
across ordinary checkpoints. A retired branch's commits stay in the canonical
commit journal by design (retained history), and data a durable pin, lease or
retained basis still reaches stays until released. The remaining gap below
stays open for M4.8b.

- Anchored release. An anchored value's replacement drops the routes of the
  records only the replaced value reached (its record and every uncarried
  member) in the anchor advance's own root step, and charges released extents
  displaced. Relational's checkpoint already lists every member a live or
  archived branch, pin, lease, reader or retained basis reaches, so nothing
  still reachable is released; a membership the door cannot read releases
  nothing. The WAL member carries the released set
  (`PersistedRecordAnchorAdvance::released`, projection domain v17) and
  recovery treats it exactly as a derived-directory retirement: the ordered
  root history verifies the route delta and the released records' older WAL
  images are historical drops, while unrecorded missing targets still refuse.
  A releasing replacement first completes a Store checkpoint (within the
  publication's own deadline and interruption), so the walk always has a
  basis (the `historical_cursors` and `store_m4_dst` reopen courts pass). A
  released record that was the root's inline tail leaves the root with no
  tail, in the publishing step, the recovery root-step check and the recovery
  candidate alike, so the next inline append opens a fresh page.
- Sealed-page repacking. A sealed segment generation at most half live is
  repacked in one root step: live records move to fresh tail pages with their
  identities, and its pages leave segment membership
  (`segment_removals`, carried in the member's canonical recovery projection,
  verified by the ordinary root-step check and folded by recovery's candidate
  rebuild, which refuses removing a page twice). A generation with nothing
  live is carried by relocating the live records of a one-page inline tail
  generation (only the tail record when that generation spans several pages)
  to a fresh page of the tail segment, vacating that tail generation with
  it, so every repack is the same canonical relocation member and a tail
  page that may hold released slots is never copied. A Store checkpoint
  precedes it, so the vacated pages' WAL
  images are never redo targets. Recovery's allocation checks count a page a
  release emptied or a repack vacated as allocated: live routes and redo
  targets bound a segment's used pages from below.
  Selection resumes from a cursor over segment membership, examines at most
  sixteen generations per call and skips a generation a durable pin has held
  since its birth.
- Arena compaction. Home maintenance drains sparse arenas (the newest once a
  quarter of its file is reclaimable) by WAL-owned extent copies and retires
  the emptied arena file, charged at its occupied bytes; an arena a durable
  pin still reads is left alone and never shadows a later sparse arena. Each
  pass first deals with the copy an earlier one left: a copy the caller's
  cancellation or deadline stopped stays live and is resumed; a refused or
  crash-recovered copy staged in a published arena is cancelled and resolved
  by covering checkpoints (within the caller's interruption); one staged in
  an arena no root has published is held, since resolving it would leave a
  file reopen cannot explain. A source an anchored replacement released
  mid-scan is skipped like a moved one.
- Exact reach windows. Every displaced artifact is protected by the roots
  from its birth through its last reader (plus inline-tail holders for a
  segment generation), so a long-lived pin holds nothing written after it. A
  vacated sealed generation is charged at the repack's source root, the last
  root that names it, never at an earlier tail step; reopen rediscovers every
  unnamed generation file by bisecting the retained roots for that same last
  root.
- `consumer_acceptance::sealed_branch_space` seals a scratch branch with a
  checkpoint, retires it and runs ordinary checkpoints: segments and arenas
  together drop below their size before retirement (2,233,020 to 2,056,943
  bytes), the footprint stays bounded across twelve checkpoints without pins,
  a crash and reopen keep every survivor, and a retained basis on the retired
  branch keeps every row. Daymark, Bank World and `space_return` (live
  sibling, `Expiring` pin, nested grandchild lease, retained audit basis,
  crash and reopen) assert that their segment files shrink; Bank World seals
  its tellers' postings with an ordinary checkpoint first, so it measures the
  tellers' own files rather than garbage maintenance had not yet compacted. The Semantic Git
  draft retirements run under a live chain of durable pins that hold the
  pre-draft generations, and assert exact pinned reads, not shrink.
- Store courts (`worth-store-court-recovery-runtime-replication-production-entry-accumulator-only-pending-wal`,
  module `historical_release`) cover the edges directly: a released inline
  tail followed by inline writes and a crash and reopen, an empty-generation
  repack beside a released tail-page slot, crashes after the repack's WAL
  append and after its root replacement, a live evacuation copy resumed by
  the next pass, and a crash-recovered copy settled by it.

Space returns over a few checkpoints: a checkpoint's own selected read root
reads what it released or moved, so each stage completes when the next
checkpoint retires that root. A retired branch's commits stay in the
canonical commit journal (retained history).

M4.8b slice 1 makes current rows slot-addressable and point reads
slot-scoped:

- `CHK26`/`REG9` paged heads. A region's head member is now a summary
  (projections, frontiers, the bare partition shape and its own page roster);
  current rows, their adjacency entries and live/reclaimable bits live in head
  page members, one per aligned 32-slot range of a slot domain. The leaf
  records the page roster (`RegionHeadPageRoster`), so checkpoint custody pins
  every page without reading one and manifest admission checks it read-free.
  Because the summary names its roster, a summary member never stands for two
  different row sets. A whole Head readmission reads the summary and every
  page under the member limit, preflights each before Serde allocates, merges
  them back into the producer's exact image and refuses a summary whose roster
  disagrees with the leaf. `CHK25` and `REG8` frames are refused with their
  typed versions; there is no dual reader.
- Slot-scoped point reads. A cold region whose whole Head exceeds its fill
  ledger or its pool ceiling (`HeadAdmissionClass::SlotScoped`) serves a
  transaction point read (`read_entity`, `read_relation`) by reading only the
  head page holding the slot, decoding only that row and charging only its
  resident bytes to the Head pool (`RegionRecordLease::Slot`); a slot no page
  covers is an authenticated absence with no read. The slot lease exposes point
  lookups only, so a partial row set never answers a whole-region question.
  Smaller regions, and any resident region, still serve through their ordinary
  Head lease.
- `consumer_acceptance::cad_brep_kernel::single_group_point_reads` reopens the
  768-face WORTH CAD group under a 128 KiB head budget: faces at the start,
  middle and end of the group read back exactly, each at the same bounded
  member cost, with `head_resident_bytes` inside 128 KiB and no borrow left;
  observing the whole model still refuses with retryable `MemoryExhausted`
  (`DenialClass::Exhausted`, `Retry(AfterBackoff)`) and releases every borrow.

M4.8b slice 2a lays the sparse-commitment foundation and fixes slice 1's
space regression:

- `CHK27`/`REG10` page facts. Every per-slot head fact (history frontiers,
  adjacency kind memberships, kind-projection fragments) moves into the head
  page holding its slot, so the summary member carries only its roster: the
  768-face group's summary was 78,495 bytes under `REG9`. Whole Head
  readmission merges the facts back exactly; a page admits only facts of its
  own range. `CHK26` and `REG9` frames are refused with their typed versions.
- Page content summaries. Each roster entry (`RegionPageContent`) carries the
  roots of the page's subtrees in the canonical Patricia content commitment
  (`AlignedSubtree`; records, and adjacency and reverse adjacency for entity
  pages) and its bitset half-words. They compose to the leaf's content digest
  bit-for-bit with no page read, manifest admission refuses a leaf whose
  roster does not, and a page alone recomputes its summary from its own rows
  at the producer's physical rows (`PartitionContentCommitment::page_content_of`),
  the reseal step a local edit needs.
- Sealed-page repacking relocates live records onto fresh pages of the tail
  segment instead of after the tail page's own records. Appending them there
  spilled into a second page whose first stayed at most half live once the
  next append superseded the tail, so slice 1's extra small head members made
  every repack recreate a sparse generation and segment files grew 16 KiB per
  checkpoint (with the fix, `REG9` passed `consumer_acceptance::sealed_branch_space`
  unchanged). Its steady-footprint window still fails under `REG10` by about
  12 KB: the Home's retained growth is about 36 KB per checkpoint (canonical
  commit records of about 5.6 KB each in segments, by design, and about
  19 KB of checkpoint-value growth in arenas, identical before slice 1)
  against the court's 32 KiB per-checkpoint slack, so the windowed peaks pass
  or fail with repack phase. `REG10` adds no live bytes there (its end-state
  footprint is within 1.5 KB of `REG9`'s). Slice 2b closes it (below).

M4.8b slice 2b closes Gap 2, and with it Milestone 4 and the Database
Foundation roadmap:

- Sparse edit custody. A transaction's probe rounds start sparse custody for
  a cold region whose whole Head cannot be admitted
  (`RelationalRegionSparseLease`, held beside, never in, the cell's Head
  lease, whose symbol admission is keyed per cell): the summary, then the
  verified bytes of each page holding a row a round reads, and that row
  alone (a decoded 32-row page measures about 126 KB, so whole pages never
  stay resident). The view answers decoded rows and authenticated absences
  and records a miss for anything else; a row miss adds the row in one new
  custody generation per round, and an enumeration, a whole or graph clone
  without a selection, or a raw partition request is a whole-region miss
  that demands the whole Head, which refuses typed `MemoryExhausted`
  (`DenialClass::Exhausted`, `Retry(AfterBackoff)`) with every borrow
  released. Declared inputs, commit-change before-images and recovery
  replay's declared regions use the same custody, and the mirror never warms
  a sparse-prepared region.
- Layered publication. Root capture publishes a sparse-prepared region as a
  layered cold region: only the touched pages are resealed (rows merged from
  the overlay, record histories advanced from the page frontiers, the content
  summary recomputed from the stored page at the producer's physical rows
  with `PartitionContentCommitment::page_content_of`), the summary is
  re-rostered, the history member is extended, the touched chunk is resealed
  and, when live membership changes, the record directory is resealed. The
  leaf is complete (its roster composes to its content digest); its source
  serves the new members from memory over the durable base, keeping the
  history member and unspilled chunks as recipes rebuilt from durable members
  it retains, with the overlay charged to the Head pool. Root and mirror both
  serve the layered region; an edit that changes a relation or adjacency
  membership, and a delete (whose commit clones its whole partition to admit
  cascades), still need the whole region.
- Incremental capture. Ordinary capture carries a layered region's recorded
  members and writes only its overlay new; Complete capture now carries any
  cold-backed region's recorded leaf (writing only overlay members) instead of
  demanding Full for every region of a new commit root, so a checkpoint after
  an edit never warms an untouched region.
- `consumer_acceptance::cad_brep_kernel` runs the editing kernel under a
  128 KiB head budget: a face edit in the 768-face group reads 7 cold members
  (the feature edit's bound holds), stays within 18 KB of head residency, and
  checkpoints, reopens (0 bytes resident) and replays a crashed second edit
  in another page from the WAL inside the budget; every face then reads as in
  a warm reference Home and the whole model readmits from its layered leaves
  (each content commitment recomputed from all rows equals its composed
  roster digest). `local_edit_commitment_parity` covers an update and a
  create (new page, grown chunk domain, resealed directory) and a delete that
  refuses typed under the budget and then commits warm over the layered
  region.
- `consumer_acceptance::sealed_branch_space` passes with its per-checkpoint
  slack set from measurement: each checkpoint value grows about 7.5 KB per
  round (a windowed peak holds two) and the segments grow with each round's
  5.6 KB canonical commit record at up to twice its live bytes under the
  half-live repack rule, in 16 KiB pages; measured peaks rise about 36 KB and
  troughs about 20 KB per checkpoint against 40 KiB of slack. The strict
  shrink across retirement is unchanged. A retired branch's commits stay in
  the canonical commit journal (retained history), as M4.8a recorded.

Milestone 4 is complete, and with it the Database Foundation roadmap. Work it
does not cover is recorded in [deferred work](../deferred-work.md#worth-store).

Semantic Git Phase 2A leaves four naming costs for follow-on work. The
`naming_fork_scaling` court measured allocation calls and requested bytes
on arm64 macOS (serial requests, debug profile).

- The first regroup reads whole name-index histories. With pages resident,
  112 → 1,120 pre-fork log records grew the index share from 394 to 1,655
  calls and 318,930 to 2,406,022 bytes (+1.251 calls and +2,070.53 bytes per
  record). Repeatedly undoing edits to the same group (20 → 200 ranges)
  adds 36.233 calls and 2,319.07 bytes per range to the index share.
  Key `NameEntry` timelines and member tenures by `(row, commit)`, so a
  commit can seek the visible revision and update its own entries.
- The first cold touch decodes up to 256 rows or 64 KiB per naming page.
  With one checkpoint and 10 → 100 post-fork log records, the first commit
  added 4.167 calls and 2,467.67 bytes per record, and the first regroup
  added 7.944 calls and 2,246.32 bytes per record. At a fixed 100 records,
  the regroup added 16.111 calls and 3,828.67 bytes per checkpoint from
  1 → 10 checkpoints and 0.646 calls and 136.85 bytes from 1 → 100.
  Use flat binary page frames to eliminate per-row decoding allocations,
  and shrink the fault granule to reduce bytes per touch.
- Capturing a fork behind its checkpoint scans the scheme's current and
  replaced rows to settle hidden writes. Growing from 40 to 400 named rows
  with one intervening regroup record per named row took 77,150 → 765,907
  calls and 8,413,922 → 77,584,407 bytes for capture. Subtracting a matched
  head-fork capture, the historical capture premium grew by 767.928 calls
  and 120,711.48 bytes per added named row and regroup record. Index replaced
  rows by commit for capture, settle only rows touched by hidden ranges,
  and seal those puts and tombstones as bounded deltas over the prior root.
- A historical group scan seeks through departed members whose replacements
  share its row prefix. With two live members and 40 → 400 departed
  members, the first regroup grew from 944 to 4,130 calls and 193,051 to
  389,605 bytes (+8.850 calls and +545.98 bytes per departed member).
  The same history axis was nearly flat on master (1.122× calls).
  Use a commit-indexed replacement stream to merge only departures in
  hidden ranges with the live prefix, or index member tenures by group and
  cutoff to enumerate only visible members.

`seal_group_log` still writes and carries `GROUP_LOG` in the CHK24 directory.
Group reads, forks and replay now use the group tables and the canonical
commit journal. CHK24 validates the group head against the log watermark,
and acknowledgement uses it to retire covered resident frames. At the next
naming-checkpoint format revision, advance retirement from the selected
coverage and remove the writer, tag, manifest fields and validation together.
Verify reopen and tail replay through the group tables and canonical journal.

### Requirements

**Durable branch lifecycle**

- Persist creation, fork, advancement, archive and deletion together with
  explicit ancestry, selected roots and branch identity.
- Fork by sharing immutable base data. Persisting branch metadata is allowed;
  copying the full base state is not the branch creation strategy.
- Preserve independent changes on divergent branches through restart.
  Equal-looking values or shared physical pages must not collapse their
  distinct semantic histories.
- Retire a deleted branch's name and drop its selected root coherently.
  A crash cannot resurrect it or make its identity available for unsafe reuse.
- Preserve retained observations of an older branch state when a current
  branch advances or is deleted, subject to the existing retention contract.
- Allow independent branch preparation to make progress without a whole-Store
  preparation lock. Final publication must still preserve lawful ordering.

**Historical and schema-aware access**

- Read retained historical records, versions, lineage and schema boundaries
  through the ordinary semantic surfaces.
- Bind every historical access to its exact retained basis. A continuation or
  cursor must not silently rebind to the latest branch head after restart.
- Preserve the difference between unavailable retained history, unsupported
  historical meaning and corrupted storage.
- Access an old version without replaying all intervening application
  operations or promoting all history into the native working set.
- Retain enough canonical coverage to reconstruct each promised view, even
  when physical indexes or materializations are discarded.

**Cold data and the native working set**

- Complete the cold-read and guarded working-state coverage introduced by
  Milestone 2, including validation reads, graph traversal, kind/adjacency
  access and historical selection.
- Serve a database larger than the resident allowance without loading the
  database, branch or full history into memory.
- Admit active native data in bounded chunks. A placement group larger than
  memory remains usable without splitting or changing its semantic identity.
- Keep head working data separate from historical versions. Opening a branch
  or reading an old version cannot pin its entire contents.
- Preserve the exact basis of warm data. Updates, eviction and rewarming
  cannot make a stale native representation appear current.
- Carry storage, cancellation and genuine memory-exhaustion failures through
  the appropriate typed outcomes. An unavailable guard or cursor must not
  become a panic, an empty result or permission to skip validation.
- Bound large-value access and in-flight fills as well as retained residency.
  Streaming cannot hide a whole-value allocation or unbounded queued work.

**Retention and safe reclamation**

- Coordinate semantic retention with physical reclamation, including every
  live branch, retained historical root, checkpoint and recovery obligation.
- Reader and cursor lifetimes must protect the bytes they can still observe.
  Closing or deleting a branch cannot release a sibling's shared data.
- Preserve canonical coverage before pruning a journal, commit representation
  or materialized base. An accelerator cannot become the sole surviving truth.
- Reclaim data that is genuinely unreachable and no longer retained.
  Repeated editing and branch deletion must return eligible space.
- Protect allocation identity across address reuse. Resident buffers,
  persisted references and recovery must distinguish an old allocation from
  a new page at the same location.
- Survive interruption during reclamation without losing reachable truth or
  permanently treating already-released data as live.
- Keep reclamation and maintenance from turning a local foreground edit into
  an unbounded scan of total retained state.

**Operational behavior and guidance**

- Preserve current results under concurrent readers, independent branch
  preparation, checkpointing and supported maintenance.
- State the growth behavior of local edits, forks, cold reads, recovery and
  reclaim in terms of the data they actually touch.
- Prove meaningful scaling behavior with headroom or equivalent-path
  comparisons. Avoid fixture-specific page totals and arbitrary aggregate
  quotas as acceptance criteria.
- Update branch/history, cold-access and retention guidance, including
  lifecycle, pressure, unavailability and safe recovery behavior.

### Completion requirements

Use data larger than the resident working set. Increase total database size
and retained history while keeping a local edit's semantic scope fixed; its
work must not become proportional to all stored data or history.

Fork, edit and advance both sides, retain historical readers, delete branches,
checkpoint, crash and reopen. Values, ancestry, lineage and retained views must
remain exact. Eligible space must be reclaimed without invalidating a live
reader, sibling branch or recovery obligation.

Cold and warm access must agree. Independent branches must make progress, and
real exhaustion or interrupted access must preserve typed outcomes and
committed truth.

The oracle runs generated fork, edit, delete, checkpoint and reclamation
sequences, comparing cold and warm reads against the reference, and interrupts
reclamation as well as publication.

Milestone 4 closes the Database Foundation roadmap.

**Closeout.** M4.8b is the roadmap's final phase. Tiering and relocation,
backup and point-in-time recovery, encryption and key lifecycle, and advanced
replication and sync remain deferred and unavailable; their owners and return
triggers stay in [deferred work](../deferred-work.md#worth-store).
