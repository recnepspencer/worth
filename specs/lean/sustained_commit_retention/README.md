# Sustained commits: checkpoint extent retirement and the bounded managed-run ledger

`SustainedCommitRetention.lean` models retained WAL and arena headroom,
staged-write retry binding retention, and managed run custody.

- The Store reserves half the range index for allocations. Checkpoint
  maintenance evacuates fragmented arenas even when they remain dense by
  bytes. `ExtentCompaction.lean` models transfer, safe retirement, and the
  separate WAL byte budget for anchored batches.
- An atomic run holds a process-local branch lease. Clean completion drops
  that lease without publishing journal frames. Durable runs retain the
  existing handoff and discharge protocol.
- Staged writes schedule a physical checkpoint when their retry bindings
  need room, even if WAL bytes remain below their trigger. Durable
  compaction retires expired terminal bindings and preserves live retries.

## Run

```
python tools/lean/run_lean.py check specs/lean/sustained_commit_retention/SustainedCommitRetention.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `staging_without_binding_pressure_would_refuse` | tiny staged writes can fill a binding registry below the WAL trigger |
| `compaction_keeps_live_retry`, `compaction_retires_expired_retry` | a durable cut retains live leases and retires expired, previously compacted and unpinned terminal bindings |
| `default_budget`, `home_budget` | the default index funds 15 ranges, the Home's 255 |
| `default_index_defers_the_ninth_hole` | the measured cliff: with 15 ranges an isolated release after 8 holes is deferred |
| `home_index_retires_up_to_the_batch_share` | a new hole can retire when the resulting Home index has at most 128 free ranges |
| `batch_share_bounded` | twice the allocation share fits the index |
| `coalescing_release_always_retires` | a release that does not grow the index is never deferred |
| `release_keeps_batch_share` | an admitted growing release always leaves one batch's reservation share free |
| `retired_garbage_bounded` | when each checkpoint retires its predecessor's garbage, garbage stays within one checkpoint's displacement for any number of checkpoints |
| `deferred_garbage_accumulates` | deferred retirement keeps every displacement charged: garbage is their sum |
| `headroomVectors_spec` | decided vectors replayed by `release_headroom_reproduces_the_lean_model_vectors` on the real allocator |
| `handoff_keeps_reportable` | the new release handoff differs from the old only by discharging a clean completion |
| `handoff_discharge_is_host_allowed` | every row it discharges passes the host discharge's own validation |
| `old_ledger_grows`, `old_commit_cost_grows` | before: N rows and N steps of ledger work per commit after N commits |
| `new_ledger_bounded`, `new_ledger_keeps_live_run`, `new_commit_cost_bounded` | durable runs retain at most the live run under this workload |
| `postureVectors_spec` | decided vectors replayed by `completed_cleanly_reproduces_the_lean_model_vectors` |

The Directory Home court `sustained_commits` measures allocations on plain
commits after 1× and 10× histories, after 1, 10, and 100 checkpoints and a cold
reopen.
