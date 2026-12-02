# Sustained commits: checkpoint extent retirement and the bounded managed-run ledger

`SustainedCommitRetention.lean` models the two defects a long run of plain
Directory Home commits exposed, and their fixes:

- **Checkpoint extent retirement**
  (`worth-store-application/src/open/physical_admission/profile.rs`,
  `worth-store/src/physical_runtime/record_serving/arena/{reconstruction,allocation}.rs`).
  Each checkpoint displaces the previous checkpoint's section extents and its
  reclaim pass retires them, unless releasing a range would grow the arena's
  free-range index past half its budget (the other half stays free for batch
  reservations). The Home funded the 64 KiB default index, 15 ranges, so after
  8 free holes no displaced extent could retire. Extent garbage then stayed
  charged and grew with every checkpoint until Store's retained-growth limit
  refused the next WAL group (`PublicationGrowth`). Relational refused, and
  World retained the open as `ProductUnpublished { OpenAttemptRetained }`
  around commit 1,450. The Home now funds a 1 MiB index (255 ranges). One
  anchored batch still reserves at most seven extent ranges
  (`batch_range_share`): when the share followed the index, a 127-extent
  checkpoint batch framed 67.7 MB for a 64 MiB WAL segment. Releases keep that
  share free instead of half the index; every budget up to the default keeps
  exactly the rule it had.
- **Managed-run ledger**
  (`worth-query-execution-obligations/src/query_obligations/managed_run/mod.rs`,
  `worth-query-execution-lineage/.../history/managed_run.rs`). Every plain
  commit is a managed direct run whose obligation row stayed after its clean
  release until a host discharge no ordinary application performs, and each
  commit cloned the whole ledger several times: about 31 more allocations per
  commit per prior commit. A run that completed, completed its cleanup and
  released every resource, with no recorded failure or cold release, is now
  discharged in the same publication as its release record.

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
| `default_budget`, `home_budget` | the default index funds 15 ranges, the Home's 255 |
| `default_index_defers_the_ninth_hole` | the measured cliff: with 15 ranges an isolated release after 8 holes is deferred |
| `home_index_retires_up_to_the_batch_share` | under the Home budget a new hole retires while fewer than 248 ranges are free (at most 248 after the release) |
| `small_budget_rule_unchanged` | every budget of at most 15 ranges, the default among them, keeps exactly the old half-budget rule |
| `batch_share_bounded` | one batch never plans more than seven extent ranges, whatever the budget |
| `coalescing_release_always_retires` | a release that does not grow the index is never deferred |
| `release_keeps_batch_share` | an admitted growing release always leaves one batch's reservation share free |
| `retired_garbage_bounded` | when each checkpoint retires its predecessor's garbage, garbage stays within one checkpoint's displacement for any number of checkpoints |
| `deferred_garbage_accumulates` | deferred retirement keeps every displacement charged: garbage is their sum |
| `headroomVectors_spec` | decided vectors replayed by `release_headroom_reproduces_the_lean_model_vectors` on the real allocator |
| `handoff_keeps_reportable` | the new release handoff differs from the old only by discharging a clean completion |
| `handoff_discharge_is_host_allowed` | every row it discharges passes the host discharge's own validation |
| `old_ledger_grows`, `old_commit_cost_grows` | before: N rows and N steps of ledger work per commit after N commits |
| `new_ledger_bounded`, `new_ledger_keeps_live_run`, `new_commit_cost_bounded` | after: at most the one live run, never lost, and bounded per-commit ledger work |
| `postureVectors_spec` | decided vectors replayed by `completed_cleanly_reproduces_the_lean_model_vectors` |

The Home court `sustained_commits` checks the ledger and allocation properties
on a real Directory Home. The `--release` `worth_sqlite_parity_probe`
`sustained_commits_tail` workload commits 2,000 consecutive commits past the old
1,444 cliff; the closing checkpoint after them is a separate open Store limit.
