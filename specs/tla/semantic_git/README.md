# Semantic Git model

`SemanticGit.tla` models World merge history and the parents Relational
records for it. `SemanticGitTrace.tla` replays an NDJSON trace against it.

    python tools/tla/run_tlc.py check specs/tla/semantic_git/SemanticGit.tla 4
    python tools/tla/run_tlc.py trace specs/tla/semantic_git/SemanticGitTrace.tla <trace.ndjson>

`SemanticGitWitnessSharedProjection` must report `NoSharedProjection`
violated. That shows the model reaches the deduplication case.

    python tools/tla/run_tlc.py check specs/tla/semantic_git/SemanticGitWitnessSharedProjection.tla 2

## Scope

The model covers parent validity on both layers, dangling parents, and the
projection of World merge parents onto a receipt. No Rust path publishes a
World merge yet, so no Rust court emits a trace for the Trace module. The
constructors are proved on the production bodies in
`crates/worth-relational-contracts/src/history/data/receipt_parents/kernel/mod.rs`.
`proofs/lean/semantic_git` proves the projection law.

## Composition still to add

`run_tlc.py` resolves sibling directories, so these owners can be instanced.
Nothing here does so yet.

| Shared action | Owner modules | State it still has to bind |
|---|---|---|
| `PublishMergeCommit` | `store_m3/StoreDurability`, `host_custody/ProductRefDurability`, `persistent_naming/PersistentNaming` | durable commit, product head move, protection permit, merge session, naming lineage |
| `PublishForkPin`, `ExpireForkLease` | `store_m3/StoreDurability` | root capture, pin durability and reader loans |
| `ImportAndPromoteFork` | `store_m3/StoreDurability` | imported closure before settlement, and the promotion fate |
| `RetireBranchRef` | `store_m3/StoreDurability` | deletion protection and its epoch |
| `CrashAndReopen` | all three | loss of volatile state and replay of recorded fates |
