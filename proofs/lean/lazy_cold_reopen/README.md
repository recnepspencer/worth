# Lazy Cold-Paged Relational/Query Reopen Proofs (Issue #692)

Formal Quint model (`specs/quint/lazy_cold_reopen/`) and Lean 4.36.0 proof suite (`proofs/lean/lazy_cold_reopen/`) specifying and proving bounded cold-residency end-to-end across Store, Relational, and Query before Rust implementation.

## Scope Notes & Architectural Boundaries

- **Sealed index root stamping (`#610`)**: `#610` owns sealed index root stamping against Store's durable basis; this model tracks `rootEpoch` and `coveredWalLsn` without a nominal `sealedIndexRoot` stub.
- **Total residency & recovery lane (`perf_laws.md:45, 77`)**: `total_residency_bounded` proves `resident.length + hotOverlay.length ≤ cap + wMax` under bounded WAL tail length `walTail.length ≤ wMax` (mirroring `ApplicationHomeCheckpointLimits`). Unbounded long-tail WAL recovery belongs to the recovery lane rather than the ordinary reopen budget.
- **Open-path `O(B)` branch-head bind**: `OpenCost.lean` explicitly models `1` step for root/manifest verification + `B = disk.branchCount` steps for branch-head/metadata catalog binding + WAL scan/sanitization + uncovered tail replay (`tailFaultCost`). Moving checkpoint-envelope, route, and catalog rebuilds out of per-row/per-envelope eager scans into `O(B)` branch-head binding is part of Issue #692's Rust implementation.
- **Store M4 root-pin reuse**: `lakefile.toml` depends directly on `../store_m4`, and `LazyColdReopen/PinBridge.lean` imports `StoreM4.PinSafety` directly to reduce bound-root GC protection to `StoreM4.PinSafety.reclaim_disjoint_preserves_active_pins`, `acquire_protects_new_and_existing_roots`, and `expireById_preserves_held_reachability`.

## Verification Commands

### Lean 4 Kernel Build & Manifest Audit

```bash
python3 tools/lean/run_lean.py build proofs/lean/lazy_cold_reopen \
  --manifest proofs/lean/lazy_cold_reopen/theorems.json
```

- Toolchain: `leanprover/lean4:v4.36.0`
- Axioms: `allowed_axioms: []` (zero custom axioms; zero `sorry`, `admit`, `native_decide`, or `@[implemented_by]`)
- Kernel-audited theorems: **43**
- File-size discipline: every `.lean` module under `proofs/lean/lazy_cold_reopen/` is `≤ 400` lines (max 367 lines).

### Quint Simulation, Reachability Witnesses, Mutant Suite & ITF Trace Replay

```bash
python3 tools/quint/run_quint.py check \
  specs/quint/lazy_cold_reopen/LazyColdReopen.qnt \
  LazyColdReopenDefault SafetyInvariant \
  --samples 10000 --steps 20

python3 tools/quint/run_quint.py trace \
  specs/quint/lazy_cold_reopen/LazyColdReopenTrace.qnt \
  <trace.itf.json>
```

## Module Layout (`proofs/lean/lazy_cold_reopen/LazyColdReopen/`)

| Module | Responsibility |
|---|---|
| `TimeM.lean` | Step-counted monad `TimeM` (`pure`, `tick`, `cost`, `bind`). |
| `Model.lean` | Core durable types (`FrameStatus`, `WalOp`, `WalFrame`, `ColdPage`, `StagedCheckpoint`, `DiskHome`, `CacheKey`, `CacheEntry`), `sanitizeWal` (`torn_tail.rs`), `uncoveredWal`, `replayWal`, `flushHotToCold`, and `ResidentPageCache` unpinned LRU admission. |
| `Runtime.lean` | `LazyRuntime`, `EagerRuntime`, `lazyOpen`/`eagerOpen`, `lazyRead`/`eagerRead`, puts & tombstone deletes, staged 3-phase checkpoint (`WriteColdPages` → `PublishRoot` → `TruncateWal`), `TraceOp`, `DiskValid`, `WellFormed`, `Lockstep`. |
| `PinBridge.lean` | Direct `StoreM4.PinSafety` bridge for bound-root GC protection and reader loan expiry safety. |
| `CacheLemmas.lean` | Associative-list, WAL sanitization, unpinned LRU cache, and cold-hydration helper lemmas. |
| `Equivalence.lean` | Open-path fail-closed integrity, torn-terminal-tail truncation equivalence, tombstone anti-resurrection, read equivalence modulo `.budgetRefused`, and progress under `cap ≥ pinnedCount + 1`. |
| `WalCheckpointLemmas.lean` | WAL append/filter, LSN-partition, and tombstone-aware cold-flush lemmas. |
| `ReadEvictSafety.lean` | `Lockstep` preservation for demand reads, unpinned LRU eviction, cursor pinning, and exact re-fault after eviction. |
| `CheckpointSafety.lean` | `Lockstep` preservation for puts/deletes, `WriteColdPages`, `PublishRoot`, and key-wise semantic invariance of `PublishRoot`. |
| `TraceSafety.lean` | `TruncateWal`, crash-and-reopen between any checkpoint phases, full trace induction, `resident_cap_invariant`, and `total_residency_bounded`. |
| `Counterexamples.lean` | 9 negative counterexample witness theorems proving removing any guard breaks equivalence, integrity, or residency bounds. |
| `OpenCost.lean` | Honest `TimeM` open-path cost model (`1 + B + W + tailFaultCost`, `0` cold faults on clean checkpoint) vs linear eager baseline. |
| `DirectoryTree.lean` | Multi-way `DirectoryTree` (`leaf` / `branch` with `[first, last]` ranges matching `DirectoryPage::Branch`), `O(height)` / `O(log N)` bounds, and direct equivalence bridge to `lazyRead`. |

## Verified Lean 4 Theorems (`theorems.json` — 43 Audited)

### Equivalence, Torn Tail, Tombstones, Cache Budget & Staged Checkpoints

| Theorem | Guarantee |
|---|---|
| `root_integrity_fail_closed` | Corrupted checkpoint root fails closed identically in lazy and eager open (`.corruptRoot`). |
| `wal_corrupt_middle_fail_closed` | Any `.corrupt` WAL frame or non-terminal `.torn` frame fails closed identically (`.corruptWal`). |
| `lazyOpen_torn_terminal_tail_eq_prefix` | Matches Store `torn_tail.rs`: a terminal `.torn` frame is truncated so `lazyOpen` on `pre ++ [torn]` equals `lazyOpen` on `pre`. |
| `lazyOpen_agrees_with_eager` | Across all `DiskHome`s, lazy and eager open agree on failure class, bound `rootEpoch`, and point reads (`0` open cold faults, `resident.length ≤ cap`). |
| `cold_page_corruption_fail_closed` | Corrupted on-disk cold page fails closed (`.corruptColdPage`) and is never admitted into `resident`. |
| `tombstone_blocks_cold_fallthrough` | Hot tombstone (`some none`) returns `.missing` directly without falling through to cold storage. |
| `dirty_hot_never_evicted` | LRU eviction, cursor pinning, and cold reads never drop or mutate `hotOverlay`. |
| `lazyRead_equiv_modulo_refusal` | Every `lazyRead` returns either `.budgetRefused` or the exact `eagerRead` result. |
| `lazyRead_progress_when_budget_allows` | When `pinnedCount rt.resident + 1 ≤ rt.cap`, `lazyRead` never returns `.budgetRefused` and equals `eagerRead`. |
| `evictOneUnpinnedLru_preserves_pinned` | Unpinned LRU eviction never evicts any cursor-pinned resident entry. |
| `fault_evict_preserves_semantics` | Demand faulting and unpinned LRU eviction preserve `Lockstep` and read equivalence modulo refusal. |
| `reFault_after_eviction_exact` | Evicting an unpinned cold page and re-faulting it yields the exact pre-eviction and eager value when budget allows. |
| `publishRoot_preserves_all_values` | Staged `PublishRoot` (advancing `rootEpoch` and `coveredWalLsn`) preserves every key's logical value. |
| `trace_preserves_equivalence_and_cap` | Arbitrary traces of reads, puts, deletes, evictions, pins, `WriteColdPages`, `PublishRoot`, `TruncateWal`, and `Crash`/`Reopen` preserve `Lockstep`, `resident.length ≤ cap`, and read equivalence modulo refusal. |
| `resident_cap_invariant` | Standalone bounded resident cache invariant (`resident.length ≤ cap`, `openColdFaults = 0`). |
| `total_residency_bounded` | Under `walTail.length ≤ wMax`, `resident.length + hotOverlay.length ≤ cap + wMax`. |

### Bound-Root Pinning under Store GC (`StoreM4.PinSafety` Bridge)

| Theorem | Guarantee |
|---|---|
| `open_acquires_bound_root_pin` | Opening acquires a live `StoreM4.PinSafety` pin on `boundRootEpoch` while preserving all prior pins. |
| `bound_root_never_reclaimed_by_gc` | Direct reduction to `StoreM4.PinSafety.reclaim_disjoint_preserves_active_pins`: GC never reclaims `boundRootEpoch`. |
| `gc_preserves_bound_root_cold_pages` | Pin-respecting GC pass preserves `coldRoots[boundRootEpoch]` identically. |
| `reader_loan_blocks_expiry_reclamation` | Direct reduction to `StoreM4.PinSafety.expireById_preserves_held_reachability`: active reader loans prevent lease expiry from exposing an epoch to GC. |
| `counterexample_reclaim_bound_root_loses_cold_page` | Negative witness: reclaiming `boundRootEpoch` without pin protection loses committed row (`missing ≠ found 42`). |

### Negative Counterexample Witness Theorems (`LazyColdReopen.Counterexamples`)

| Theorem | Broken Guard Witnessed |
|---|---|
| `counterexample_skip_wal_replay_breaks_equivalence` | Skipping WAL replay serves stale `10` instead of `99`. |
| `counterexample_skip_root_check_breaks_fail_closed` | Skipping root check opens a corrupt Home eager open refuses. |
| `counterexample_accept_corrupt_wal_middle_breaks_fail_closed` | Accepting middle WAL corruption opens a Home spec/eager open refuses. |
| `counterexample_apply_torn_terminal_frame_breaks_equivalence` | Applying a terminal torn frame serves uncommitted `999` instead of valid prefix `50`. |
| `counterexample_refuse_torn_terminal_tail_drops_valid_prefix` | Refusing a terminal torn tail drops a recoverable prefix. |
| `counterexample_drop_tombstone_resurrects_row` | Ignoring a hot tombstone resurrects deleted cold row `10` instead of `.missing`. |
| `counterexample_evict_dirty_hot_breaks_equivalence` | Evicting dirty `hotOverlay` loses an uncheckpointed write (`10 ≠ 99`). |
| `counterexample_unversioned_cache_key_serves_stale_after_publish` | Keying resident cache by `pageId` without `rootEpoch` serves stale `10` after `PublishRoot` (`77`). |
| `counterexample_unbounded_cache_exceeds_cap` | Unbounded admission violates `resident.length ≤ cap` (`2 > 1`). |

### Honest Open-Path Cost (`OpenCost`) & Multi-Way `DirectoryTree` (`DirectoryTree`)

| Theorem | Guarantee |
|---|---|
| `lazyOpenTimed_val_eq_lazyOpen` | Step-counted `lazyOpenTimed` computes the exact same value as `lazyOpen`. |
| `lazyOpen_steps_bound` | `lazyOpenTimed` takes `≤ 1 + B + W + |uncovered| + tailFaultCost(uncovered)` steps. |
| `lazyOpen_clean_checkpoint_cost` | Clean post-checkpoint reopen (`walTail = []`) incurs `0` cold page faults and `1 + B` steps, independent of `N` and `C`. |
| `lazyOpen_steps_independent_of_cold_rows_and_history` | Equal `(branchCount, coveredWalLsn, walTail)` yields identical reopen steps regardless of cold rows `N` and history `C`. |
| `eagerOpen_steps_linear_in_cold_rows` | Baseline contrast: eager open scales linearly with total cold rows `N`. |
| `DirectoryTree.faultRead_steps_le_height` | Multi-way `DirectoryTree` descent faults `≤ t.height` cold pages (`≤ 1` per level). |
| `DirectoryTree.faultRead_steps_le_maxDepth` | Depth-bounded corollary matching `MAX_DIRECTORY_DEPTH = 64` (`cursor.rs:16`). |
| `DirectoryTree.firstPointRead_steps_le_height` | First point read takes `≤ 1 + t.height` steps. |
| `DirectoryTree.firstPointRead_hot_hit_zero_cold_faults` | Hot-overlay hits (live put or tombstone) return in `1` step with `0` cold page faults. |
| `DirectoryTree.uniformDepth_fanout2_height_le_log2` | Uniform-depth multi-way trees with internal fan-out `≥ 2` satisfy `t.height ≤ Nat.log2 t.leafCount + 1`. |
| `DirectoryTree.firstPointRead_log_bound` | End-to-end `O(log N)` first point read bound: `≤ Nat.log2 t.leafCount + 2` steps. |
| `DirectoryTree.faultRead_matches_coldReadResult` | On canonical multi-way trees, `faultRead` equals `coldReadResult t.allPages k`. |
| `DirectoryTree.lazyRead_matches_directoryTree` | Directly connects `DirectoryTree.faultRead` / `firstPointReadTimed` to `LazyRuntime.lazyRead` modulo `.budgetRefused`. |

## Quint Verification Matrix (`specs/quint/lazy_cold_reopen/`)

- **Default model (`LazyColdReopenDefault`)**: `SafetyInvariant` (conjunction of `ResidentWithinBudget`, `LazyMatchesEagerOnRead`, `DirtyHotNeverEvicted`, `FailClosedOnCorruption`, `TornTerminalTailRecovers`, `BoundRootNeverReclaimed`, `OpenDoesNotHydrateColdPages`) passed `10,000` samples × `20` steps (`0` violations).
- **Reachability witnesses** (all 4 violated as expected, confirming non-vacuity):
  - `noColdReopenEvictRefault` — reached post-checkpoint reopen → cold page fault → LRU eviction of page `p` → subsequent re-fault of `p`.
  - `noWalRecoveryAfterCrash` — reached crash + reopen replaying non-empty uncovered WAL into `hotOverlay`.
  - `noFailClosedRefusal` — reached fail-closed open refusal on corrupt root or `CorruptWalMiddle`.
  - `noPinnedBudgetRefusal` — reached fail-closed `readRefused` when all `RESIDENT_CAP` slots are pinned.
- **Negative mutants (`LazyColdReopenMutants.qnt`)** — all **11** mutants killed by their target invariants:
  - `SkipsWalReplay` → violates `DirtyHotNeverEvicted`, `LazyMatchesEagerOnRead`
  - `SkipsRootIntegrityCheck` → violates `FailClosedOnCorruption`
  - `AcceptsCorruptWalMiddle` → violates `FailClosedOnCorruption`
  - `AppliesTornTerminalFrame` → violates `FailClosedOnCorruption`, `LazyMatchesEagerOnRead`
  - `RefusesTornTerminalTail` → violates `TornTerminalTailRecovers`
  - `DropsTombstoneResurrectsRow` → violates `LazyMatchesEagerOnRead`
  - `EvictsDirtyPages` → violates `DirtyHotNeverEvicted`
  - `UnboundedResidentCache` → violates `ResidentWithinBudget`
  - `ServesCorruptColdPage` → violates `FailClosedOnCorruption`
  - `EagerHydratesOnOpen` → violates `OpenDoesNotHydrateColdPages`
  - `ReclaimsBoundRoot` → violates `BoundRootNeverReclaimed`
- **ITF trace replay (`LazyColdReopenTrace.qnt`)**: includes `readRefused` in `State`; verified with `tools/quint/run_quint.py trace` (valid trace covering staged checkpoint, reopen, cursor pinning, budget refusal, and tombstone delete passed `rc=0`; mutated trace with wrong `readValue` failed `rc=1`).

## Planned `proof-mirror:` Pins (for Rust Implementation)

Once Issue #692 lands in Rust, add exact `specs/proof_mirror_check.py` header comments to the mirroring `.lean` modules in the required format:

```lean
-- proof-mirror: <repo-path>:<start>-<end> sha256:<hex>
```

Target Rust implementation files to pin once landed:
1. `workspaces/worth-query/crates/worth-query-host/src/application_home/opening/` (`prepare_directory`, `finish_existing_home`)
2. `crates/worth-relational/src/durability/authority/runtime_rebuild/checkpoint_restore/installation.rs`
3. `crates/worth-relational-durability/src/durability/medium_recovery_readmission.rs`
4. `crates/worth-relational-durability/src/durability/log/native_checkpoint_codec/cold_checkpoint.rs`
5. `crates/worth-relational-storage/src/storage/residency/chunked/page_cache.rs`
6. `crates/worth-relational-storage/src/storage/residency/chunked/paged_directory/cursor.rs` & `page.rs`
7. `crates/worth-relational-storage/src/storage/residency/cell/eviction.rs`
