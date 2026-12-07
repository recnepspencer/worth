# Fuzzy checkpoint pre-drain: commits wait only for the fenced delta

`UnfencedCheckpointPredrain.lean` models how a fuzzy Store checkpoint admits
itself beside WAL-first commits
(`committed_publication.rs::fence_and_publish_committed_chain`,
`checkpoint/capture.rs::admit`, `capture/execution.rs::execute`) and why
`Slice::RepackCheckpoint` (`worth-store-application` `checkpoint/reclaim.rs`)
and a repack slice's covering checkpoint (`select_sealed_repack_within_request`)
may run without the Home journal writer.

On master the checkpoint took the install fence first and then published the
whole committed backlog under it, during which every WAL-first commit waited at
`install_committed_root` (192–431 ms install-fence waits among the 20 slowest
commits of instrumented `--release` 2,000-commit `single_row_update` runs). The trailing repack
checkpoint additionally held the Home journal writer, so commits waited at
writer admission for the whole checkpoint. Now the checkpoint pre-drains the
chain with the same unfenced publication the background drainer runs, fences,
and publishes only what installed meanwhile; the repack checkpoint takes no
writer hold.

The fence is still taken before the publication whose root the checkpoint
captures and is still released only when `execute` returns, after the binding
records were written: no WAL-first commit installs between the captured root
and compaction, so every completed binding compacted names a commit in the
certified root.

## Measured

`worth_sqlite_parity_probe --workload single_row_update --measured 2000`,
`--release`, 5 alternating base (`ba0076b9c5`) / after pairs, medians:

| | p50 | p95 | p99 | max | mean | full syncs | dir syncs | files | footprint |
|---|---|---|---|---|---|---|---|---|---|
| base | 5.56 ms | 15.05 ms | 127.7 ms | 815 ms | 10.41 ms | 4,336 | 436 | 2,235 | 206.0 MB |
| after | 4.75 ms | 6.70 ms | 118.7 ms | 651 ms | 8.88 ms | 4,196 | 409 | 2,106 | 195.1 MB |

The remaining p99 is the ~20 commits per run that fall back from WAL-first to
per-commit publication because `successor_frames::bound` charges a potential
canonical repack of the record and free-space trees; this change does not
touch that bound.

## Run

```
python tools/lean/run_lean.py check specs/lean/unfenced_checkpoint_predrain/UnfencedCheckpointPredrain.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `inv_init`, `inv_step`, `inv_reachable` | the invariant holds in every reachable state, for any interleaving of commits, other publishers (drainer, inline commit publication) and the checkpoint, failures and restores included |
| `compacted_in_root` | every binding a checkpoint compacts as completed names a commit inside its certified root |
| `captured_root_published` | the captured root is the published root, on media |
| `no_installed_commit_lost` | every installed commit stays in the chain, a taken chain, or the durable root |
| `predrain_runs_unfenced` | pre-drain writeback never holds the fence |
| `install_enabled_while_unfenced` | a commit installs beside every unfenced phase; no step reads the writer |
| `fence_only_in_window` | the fence is held only from `fence` to `release` |
| `fenced_publication_after_mark` | the hold bound: the fenced publication writes only commits installed after the last pre-drain took its chain |
| `rounds_bounded`, `fence_follows_predrain` | 1..`R` pre-drain publications precede the fence |
| `vector_fenced_publication_is_the_delta`, `vector_install_beside_predrain` | the backlog is written unfenced and a commit installs beside it |
| `mutant_master_writes_backlog_fenced` | master writes the whole backlog under the fence and refuses an install beside it |
| `mutant_early_release_compacts_outside_root` | releasing the fence before compaction certifies a binding outside the root |
| `mutant_no_fenced_publish_compacts_outside_root` | capturing after the pre-drain without a fenced publication does too |
| `mutant_unfenced_install_compacts_outside_root` | an install that ignores the fence does too |
| `prod_refuses_mutant_traces` | the production model refuses each mutant's violating step |
