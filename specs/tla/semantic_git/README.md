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
    quint test specs/quint/semantic_git/SemanticGit.qnt --main=SemanticGitSound --max-samples=1
    quint run specs/quint/semantic_git/SemanticGit.qnt --main=SemanticGitSound --invariant=inv \
      --max-samples=200000 --max-steps=40
    quint test specs/quint/semantic_git/SemanticGitMutants.qnt --main=<Mutant> --max-samples=1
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

The composed model is too large for Apalache. `SemanticGitVerify.qnt` composes
the same five owners over a compact root (a staged answer, not a staged copy of
the Home; commits in a map over a fixed range of ids) and is checked
exhaustively to eight steps, one slice of its requests at a time (merge, review,
fork), every slice with all five owners and every crash and recovery:

    quint verify specs/quint/semantic_git/SemanticGitVerify.qnt --main=SemanticGitVerify<Slice> \
      --invariant=inv --max-steps=8
    python3 tools/quint/run_quint.py refute specs/quint/semantic_git/SemanticGitVerify.qnt \
      <VerifyMutant> <Invariant> --verify <N>
    quint verify specs/quint/persistent_naming/PersistentNaming.qnt \
      --main=PersistentNamingChecked --invariant=inv --max-steps=6

Owner-emitted traces of real Homes on both media:

    WORTH_DST_TRACE_DIR=<dir> cargo test --manifest-path workspaces/worth-query/Cargo.toml \
      -p worth-query-court-decl-host-macros --test worth_query_court_decl_host_macros -- _trace
    python3 tools/quint/run_quint.py trace specs/quint/semantic_git/SemanticGitTrace.qnt <dir>/*.itf.json
