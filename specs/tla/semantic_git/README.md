# Semantic Git model: migrated to Quint

The TLA+ model that lived here (`SemanticGit.tla`, its trace module and the
`SemanticGitWitnessSharedProjection` witness) is replaced by the composed Quint
model in [`specs/quint/semantic_git/`](../../quint/semantic_git/). Nothing in the
tree instances the TLA+ files any longer, so they are deleted rather than kept
beside their successor.

## What moved where

| TLA+ (deleted) | Quint |
|---|---|
| `SemanticGit.tla`: World parents, selected Relational commit, receipts | `SemanticGit.qnt`, module `SemanticGit`: `Commit.parents`, `Commit.selected`, `Git.receipts` |
| `TypeOK`, `WorldParentsValid`, `ReceiptParentsValid`, `NoDanglingParent`, `ProjectionFaithful` | the invariants of the same names (`NoDanglingParent` now also holds a promoted parent local after its fork is discarded, Inv 12) |
| `PublishOrdinary`, `AdvanceOtherComponent`, `PublishMergeCommit` | `Edit` (an `"other"` edit selects its parent's Relational commit), `Step(_, _, "publish")` |
| `SemanticGitWitnessSharedProjection.tla` (`NoSharedProjection` must be violated) | witness `SharedProjection`, reached by `sharedProjectionTest` |
| `SemanticGitTrace.tla` + `run_tlc.py trace` (no Rust emitter existed) | `SemanticGitTrace.qnt` + `run_quint.py trace`, fed by the owner-emitted ITF traces of the `semantic_git_trace` courts |

The composition the old README listed as still to add is now in the model. Every
request is one Store commit of `StoreDurability.qnt` (a Quint port of the commit
barriers and recovery of `specs/tla/store_m3/StoreDurability.tla`); main and the
personal workspace are each a `ProductRefDurability.qnt` (a port of
`specs/tla/host_custody/ProductRefDurability.tla`) integrated by gesture across
those barriers; WorkflowMerge (`specs/quint/workflow_merge/WorkflowMerge.qnt`) is
imported as it is and prepared and published with each merge between main and
eco; and `PersistentNaming.qnt` (`specs/quint/persistent_naming/`, a port of the
publish and replay slice of `specs/tla/persistent_naming/PersistentNaming.tla`)
stages main's naming lineage with the commit, publishes it at the seal, drops it
when recovery drops the commit and replays it on reopen. `PublicationAtomic`
holds all five owners to one Store commit, its naming conjunct being
`NamingLineageAtomic`. The Persistent Naming 7B lineage fold is checked by
`LineageReplayExact`. The TLA+ owner models stay the authority for the parts of
their protocols no Semantic Git shared action binds.

| Shared action (§9.4) | Quint actions | Bound owners |
|---|---|---|
| `PublishMergeCommit` | `Step(_, _, "publish")` across `Flush`, `Seal` | Store commit, `MainRef` gesture, WorkflowMerge prepare/publish, `PersistentNaming` stage/publish, naming fold, audit |
| `PublishForkPin`, `ExpireForkLease` | `ForkEnvironment`, `ExpireForkLease`, `DiscardFork`, `Reclaim`, `OpenLoan`, `CloseLoan` | Store commit and segment custody |
| `ImportAndPromoteFork`, `ExportImportArchive` | `Promote`, `RecoverPromotion`, `ExportArchive`, `TamperArchive`, `ImportArchive` | Store commit carrying import, settlement and PromotionKey fate |
| `RetireBranchRef` | `Retire` | Store commit, protection epoch and `forbid_delete` |
| `CrashAndReopen` | `Crash`, `BeginRecover`, `Resolve(resolved, _)`, `Reopen` | every owner: one recovery choice applies or drops the staged commit everywhere; `PersistentNaming` drops or publishes the staged lineage and replays its log on reopen |
| `EraseAndMerge` | none | forward compatibility: WORTH has no record erasure, so Inv 19, S21 and M16 have nothing to bind |

## Checking it

Quint 0.31 with its Apalache 0.51.1 server:

    quint typecheck specs/quint/semantic_git/SemanticGit.qnt
    quint test specs/quint/semantic_git/SemanticGit.qnt --main=SemanticGitSound \
      --max-samples=1 --backend=typescript
    quint run specs/quint/semantic_git/SemanticGit.qnt --main=SemanticGitSound --invariant=inv \
      --max-samples=200000 --max-steps=40
    quint test specs/quint/semantic_git/SemanticGitMutants.qnt --main=<Mutant> \
      --max-samples=1 --backend=typescript
    quint verify specs/quint/semantic_git/StoreDurability.qnt --main=StoreDurabilityChecked \
      --invariant=inv --max-steps=10
    quint verify specs/quint/semantic_git/ProductRefDurability.qnt \
      --main=ProductRefDurabilityChecked --invariant=inv --max-steps=10

`SemanticGitSound`'s runs drive a Home into each of the eight non-vacuity
witnesses and every scenario a mutant breaks, checking every invariant after
every barrier; each module of `SemanticGitMutants.qnt` turns one rule off and its
run reaches the invariant that falls. Uniform random runs over `step` rarely
reach the merge witnesses; `--step=mergeStep` (edits, cuts and merges only)
reaches all of them:

    quint run specs/quint/semantic_git/SemanticGit.qnt --main=SemanticGitSound --invariant=inv \
      --step=mergeStep --max-samples=10000 --max-steps=60 \
      --witnesses=CrissCrossMerged CrissCrossConflicted RebacMergeRefused CausalRecomputed \
      CrossProgramRefused SharedProjection

For Apalache, `SemanticGitVerify.qnt` composes the same five owners over a
bounded root with binary field values and a linear source history. Its merge,
review and fork entry points restrict which requests can begin. Each uses the
same Store barriers, including crash and recovery. The focused publication
check exercises a side edit followed by a merge or a main naming retirement
followed by a restore. It allows a crash at any barrier and both outcomes of
an indeterminate WAL flush.

    quint verify specs/quint/semantic_git/SemanticGitVerify.qnt --main=SemanticGitVerifyMerge \
      --step=publicationStep --invariant=inv --max-steps=8

The custody check also exercises a live loan across lease expiry and workspace
ref publication, with the same Store barriers.

    quint verify specs/quint/semantic_git/SemanticGitVerify.qnt --main=SemanticGitVerifyFork \
      --step=custodyStep --invariant=inv --max-steps=8

Omit the `--step` option for the broader request spaces. Use
`--main=SemanticGitVerifyReview` and `--main=SemanticGitVerifyFork` for the
review and fork request spaces. The full model's deterministic witnesses
exercise longer histories, including two merge bases and a reverted elevation
still present in a source's incoming history. It also revokes a live ancestor
forker's grant while the acting principal and the child forker retain theirs.

    quint verify specs/quint/persistent_naming/PersistentNaming.qnt \
      --main=PersistentNamingChecked --invariant=inv --max-steps=6
    python3 tools/quint/run_quint.py refute specs/quint/semantic_git/SemanticGitVerify.qnt \
      <VerifyMutant> <Invariant> --verify <N>

Owner-emitted ITF traces cover branch histories and forks, S4/S24 archive
frontier refusal, checksum refusal and import followed by approval, S14b
attested prefix selection under ties, rollback and retention, S16 scoped
preview and disclosure refusal, S20 scoped impact and S22 cross-program preview
refusals. The archive settlement trace combines import and approval into one
model request. World clock traces observe the owner directly in Memory and in
the durable journal fixture, including its reopen.

    export WORTH_DST_TRACE_DIR=<dir>
    cargo test --manifest-path workspaces/worth-query/Cargo.toml \
      -p worth-query-court-decl-host-macros --test worth_query_court_decl_host_macros -- _trace
    WORTH_IMPLEMENTATION_BUILD_ID=00000000-0000-4000-8000-000000000001 \
      cargo test --manifest-path workspaces/worth-query/Cargo.toml \
      -p worth-query-court-decl-host-application-graph --test worth_query_court_decl_host_application_graph \
      -- program_version_merge
    cargo test -p worth-court-runtime-world --test worth_court_runtime_world -- frontier_index
    cargo test -p worth-court-runtime-world --test worth_court_runtime_world -- publication_time
    python3 tools/quint/run_quint.py trace specs/quint/semantic_git/SemanticGitTrace.qnt <dir>/*.itf.json

The ITF emitter writes logical `Flush` and `Seal` markers **after** the runtime
call returns. Replay checks that the model explains the completed reply and
observed state. Its recovery rows model an idle close and reopen. Quint's
symbolic crash transitions exercise the modeled barriers. Physical evidence
for mid-barrier interruption requires a separate crash-cut test that kills
the writer at the actual durability boundary and inspects recovery in a new
process. The Store [extent-release crash court](../../../workspaces/worth-store/crates/worth-store-court-application/tests/worth_store_court_application/process/application/host_oracle/adversarial/cumulative_oracle/store_m4_dst/s7_extent_crash.rs)
kills a child paused at a physical cut. The Query [durable retry court](../../../workspaces/worth-query/crates/worth-query-court-decl-host-integration/tests/worth_query_court_decl_host_integration/process/host/durable_retry/child_reexecution.rs)
exercises a lost reply after publication with a real process kill. The full
Semantic Git S10 process-kill matrix remains open.

The Rust S20 courts cover producer recomputation and scoped impact on both
media. Conditional arm retirement remains a model and kernel obligation.
The [capability index](../../../docs/capability-index.md#open-capability-gaps) records
the reversible arm projection needed to connect it to production branch
merge.
