# Cached WAL append handle and reused mutation workers

`WalAppendHandle.lean` models two Store hot-path changes:

- The media owner keeps the open handle of the artifact last appended or
  synchronized (`worth-store-physical-backend/src/filesystem_media/artifact_tree/append_handle.rs`).
  A warm append or sync of the active WAL segment skips the directory open,
  the file open, the handle duplication and the identity query it used to
  pay on every commit. Every other admitted mutation (`begin_mutation`), lost
  ownership, a failed append or sync, and close drop the handle before their
  effect. Nothing is cached while a fault schedule is installed.
- Managed Store mutations run on reused workers
  (`worth-store/src/physical_runtime/durability/lifecycle/managed_work/worker_pool.rs`).
  A finished worker parks; the next mutation goes to a parked worker, or to a
  new one only when none is free, so no mutation waits behind another. At
  most four workers stay parked and `stop_and_drain` joins every worker.

## Run

```
python tools/lean/run_lean.py check specs/lean/wal_append_handle/WalAppendHandle.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `stepC_inv` | the slot holds only the file its path names now |
| `run_equiv`, `cold_run_equiv` | cached and open-per-append runs write the same bytes to the same file identities at the same offsets and leave the same filesystem |
| `append_targets_current_file` | every cached write goes to the file its path currently names: no stale handle is written |
| `mutation_sees_no_open_handle`, `invalidating_ops_empty_slot` | remove, rename, truncate, create, I/O error and close reach the filesystem with nothing cached, so no open handle blocks a delete or rename |
| `failed_append_empties_slot` | a denied or indeterminate append keeps nothing open |
| `warm_append_cost`, `warm_run_cost`, `cold_then_warm_cost` | a warm append costs 0 directory opens, 0 file opens, 0 duplications; one cold append then any warm sequential appends cost one of each |
| `vectorTrace_opens`, `vectorTrace_slot`, `vectorTrace_writes` | decided trace replayed by the Rust court `append_handle_reproduces_the_lean_model_vectors` |
| `dispatch_inv`, `pickup_inv`, `finish_inv`, `stop_inv`, `queued_has_worker` | `parked = free + queued`: a queued mutation always has a parked worker, so none waits behind a running one |
| `finish_bounded` | at most `maxParked` (4) workers stay parked |
| `warm_mutation_spawns_nothing`, `warm_mutations_spawn_nothing` | a warm pool runs any number of sequential mutations with 0 thread spawns |
| `stopped_pool_drains` | after stop no worker is parked or running, so joining every worker returns |

The Rust courts `filesystem_media::tests::artifact_append_handle` and
`managed_work::worker_pool_tests` check the same properties on the real
owner and pool.
