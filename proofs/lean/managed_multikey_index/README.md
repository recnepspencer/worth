# Issue #610 — Managed Multi-Key Index Formal Specification & Proofs

Pre-implementation formal verification for Issue #610 (**multi-key posting-list
managed index, quantized integer BM25 top-k ranked reads with block-max subtree
upper-bound pruning, pinned-snapshot managed-index reads with `StoreM4.PinSafety`
reader loans, and persisted sealed index pages across split non-atomic
checkpoints and Arch Law 18 cold reopen**).

- **Quint specification:** `specs/quint/managed_multikey_index/`
  - `ManagedMultikeyIndex.qnt` — parameterized state machine + `ManagedMultikeyIndexDefault` + `NoBlockPruned` reachability witness
  - `ManagedMultikeyIndexMutants.qnt` — 6 single-rule fault-injection mutants
  - `ManagedMultikeyIndexTrace.qnt` — ITF trace replay harness (`tools/quint/run_quint.py trace`) checking `topKResult`, `probeResult`, `pinnedReadResult`, and `lifecycleStatus`
- **Lean 4 proofs:** `proofs/lean/managed_multikey_index/` (`leanprover/lean4:v4.36.0`, path dependency on `../store_m4` for `StoreM4.PinSafety`, zero `sorry`, zero `admit`, zero `native_decide`, `allowed_axioms: []`, every `.lean` file <= 400 lines)

## Verification Commands

```bash
# Quint simulation (sound model: 10,000 samples x 20 steps)
python3 tools/quint/run_quint.py check \
  specs/quint/managed_multikey_index/ManagedMultikeyIndex.qnt \
  ManagedMultikeyIndexDefault SafetyInvariant --samples 10000 --steps 20

# Quint pruning reachability witness (must FAIL to prove block pruning fires)
python3 tools/quint/run_quint.py check \
  specs/quint/managed_multikey_index/ManagedMultikeyIndex.qnt \
  ManagedMultikeyIndexDefault NoBlockPruned --samples 5000 --steps 20

# Lean 4 build + kernel theorem & axiom audit
python3 tools/lean/run_lean.py build proofs/lean/managed_multikey_index \
  --manifest proofs/lean/managed_multikey_index/theorems.json
```

## Verified Lean 4 Theorems

| Module | Theorem | Property Proved |
|---|---|---|
| `TimeM` | `foldlStep_val`, `foldlStep_steps` | Step-counting fold semantics and exact `\|l\|` abstract step count |
| `CanonicalEmit` | `canonicalizeEmit_sorted`, `canonicalizeEmit_nodup`, `canonicalizeEmit_positive` | Framework emission canonicalizer yields strictly sorted, duplicate-free, positive-`tf` postings by construction |
| `CanonicalEmit` | `canonicalizeEmit_lookup_sum` | Duplicate keys emitted by a row are combined by exact `tf` summation for BM25 |
| `PostingList` | `sortedPostings_eq_of_lookup_eq` | Structural extensionality for strictly sorted `(key, row, tf)` posting lists |
| `PostingDelta` | `applyDelta_equiv_rebuild` | Incremental update deriving retracted keys from `emit(beforeRow)` equals full `rebuild` |
| `PostingDelta` | `applyRowDelta_steps_bound` | Exact abstract posting-edit count `\|emitCanonical(beforeRow)\| + \|emitCanonical(afterRow)\|` |
| `PostingDelta` | `skipRetract_breaks_rebuild` | Negative witness: omitting old-key retraction breaks `OrderedPostingIndex` rebuild equivalence |
| `PostingProbes` | `andProbe_equiv_tableScan`, `orProbe_equiv_tableScan` | Two-pointer sorted merge AND/OR probes match canonical table scans |
| `PostingProbes` | `rangeProbe_sorted`, `rangeProbe_equiv_tableScan` | Ordered key-range `[kLo, kHi]` scan with row deduplication is strictly sorted and matches table scan |
| `BM25` | `tfNormQuant_mono`, `bm25TermScore_mono` | Quantized integer BM25 monotonicity in `tf <= maxTf` and `docLen >= minDocLen` |
| `BM25` | `blockBm25UpperBound_sound` | Per-term bounded `BlockSummary { maxTf, minDocLen, docCount }` upper bound dominates every authorized row score in the block |
| `BM25` | `authorized_stats_independent_of_hidden_rows` | Hidden/unauthorized rows never perturb corpus stats (`totalDocs`, `avgDocLen`, `termDf`) or authorized BM25 scores |
| `TopK` | `beats_irrefl`, `beats_asym`, `beats_trans`, `beats_tiebreak_by_rowId` | Deterministic strict ranking with ascending `rowId` tie-breaking |
| `TopK` | `prunedTopK_eq_exactTopK` | Block-max upper-bound pruning (with zero-score filtering and `rowId` dedup) equals unpruned scan |
| `TopK` | `unsound_upperBound_breaks_prunedTopK` | Negative witness: under-approximating upper bound breaks top-k exactness |
| `TopKBM25` | `toRankedBlock_sound`, `prunedBm25TopK_eq_exactBm25TopK` | End-to-end BM25 top-k equivalence over `PostingBlock`s with soundness proved directly from block summaries |
| `TopKBM25` | `prunedTopKCosted_val`, `prunedTopKCosted_visits_fewer_blocks` | Concrete BM25 pruning-occurs witness: pruned search strictly pays fewer steps than unpruned scan |
| `PinnedSnapshot` | `unauthorized_branch_denied_before_lookup` | Branch-head admission check runs before any root lookup |
| `PinnedSnapshot` | `unauthorized_source_denied_before_pinned_lookup` | A current grant cannot open a Source refused at the pinned commit |
| `PinnedSnapshot` | `ready_pin_survives_lifecycle_and_commits` | Shared-`Arc` in-memory root captured while `Ready` survives later commits and lifecycle transitions |
| `PinnedSnapshot` | `nonready_pin_builds_or_refuses` | Snapshots pinned outside `Ready` (`Evicted`/`Rebuilding`/etc.) explicitly cold-build at the pinned basis or return typed `refusedNotReady` |
| `PinnedSnapshot` | `inflight_reader_loan_protects_durable_root_across_trace` | Inductive trace safety using `StoreM4.PinSafety.expireStep_retains_protection_while_held` and `reclaim_disjoint_preserves_active_pins` (derived from `activeReaderLoans > 0`) |
| `PinnedSnapshot` | `reading_live_root_contaminates_pinned_snapshot`, `reclaim_ignoring_reader_loan_loses_durable_root` | Negative witnesses for live-root contamination and loan-oblivious durable reclamation |
| `PersistedPages` | `reopenIndex_equiv_rebuild` | Under `CommitInjective`, validated root stamp + commitment + unapplied WAL replay via `emit(beforeRow)` equals full rebuild |
| `PersistedPages` | `reopenIndex_idempotent_over_untruncated_wal` | Replaying untruncated WAL (`applied ++ tail`) after a crash before `TruncateWal` is idempotent in value and steps |
| `PersistedPages` | `reopenIndex_rebuilds_on_corruption`, `reopenIndex_rebuilds_on_stamp_mismatch`, `reopenIndex_rebuilds_on_ahead_of_authority` | Arch Law 18: corruption, `branchIncarnation`/`domainIdentity`/`domainVersion` mismatch, or `indexBasis > dataBasis` discards derived index and transitions to `rebuilding` |
| `PersistedPages` | `reopenIndex_steps_bound` | `One abstract admission operation plus unapplied WAL delta steps |
| `PersistedPages` | `skipping_wal_on_reopen_diverges` | Negative witness: skipping unapplied WAL replay on reopen diverges from authoritative rows |

## Quint Mutant & Witness Results

All 6 single-rule mutants in `ManagedMultikeyIndexMutants.qnt` violate their target invariant, and the pruning reachability witness `NoBlockPruned` is violated on `ManagedMultikeyIndexDefault`:

| Module / Check | Disabled Rule / Witness | Outcome |
|---|---|---|
| `ManagedMultikeyIndexDefault` (`SafetyInvariant`) | All rules enabled (`10,000` samples × `20` steps) | Passed (`0` violations) |
| `ManagedMultikeyIndexDefault` (`NoBlockPruned`) | Reachability witness proving BM25 block pruning fires | Violated as required |
| `SkipsOldKeyRetraction` | `RETRACT_OLD_KEYS = false` | Violates `IncrementalMatchesRebuild` |
| `UnsoundBm25UpperBound` | `SOUND_BM25_UPPER_BOUND = false` | Violates `TopKPruningExact` |
| `ReadsLiveInsteadOfPinned` | `READ_PINNED_ROOT = false` | Violates `PinnedSnapshotIsolated` |
| `IgnoresReaderLoanOnDurableReclaim` | `RESPECT_READER_LOAN_ON_DURABLE_RECLAIM = false` | Violates `PinnedSnapshotIsolated` |
| `AcceptsAheadOfAuthorityOrWrongVersionIndex` | `VALIDATE_INDEX_STAMP_AND_DIGEST = false` | Violates `PersistedReopenExactAndArchLaw18` |
| `SkipsWalDeltaOnReopen` | `REPLAY_WAL_DELTA_ON_REOPEN = false` | Violates `PersistedReopenExactAndArchLaw18` |

## Exhaustive bounded Quint check

`ManagedMultikeyIndexBounded.qnt` imports the same actions and invariants as
simulation and ITF replay. It bounds an execution to seven transitions and
uses two posting blocks, a small edit alphabet, and the real checkpoint,
corruption, and reopen actions. TLC exhausted 121,566 distinct states and
found zero violations. It found counterexamples for both lowered scoring
bounds and admitting damaged persisted pages. The healthy model also
reached a corrupt-root refusal.

Run from a scratch directory inside the worktree. Set `model` to the absolute
path of `specs/quint/managed_multikey_index/ManagedMultikeyIndexBounded.qnt`.

```sh
printf '%s\n' '{"workers":4}' > tlc-workers.json
quint verify "$model" --backend=tlc --tlc-config=tlc-workers.json \
  --main=ManagedMultikeyIndexBounded --invariant=safety
quint verify "$model" --backend=tlc --tlc-config=tlc-workers.json \
  --main=ManagedMultikeyIndexBounded --observation=discardedCorruptRoot
quint verify "$model" --backend=tlc --tlc-config=tlc-workers.json \
  --main=UnderestimatedPostingBound --invariant=exactRanking
quint verify "$model" --backend=tlc --tlc-config=tlc-workers.json \
  --main=AdmitsDamagedPostingPages --invariant=rejectsDamagedRoot
```

The final two commands must report invariant violations.

## Production mirror coverage

`PostingTree.lean` proves that unioning intersecting summaries preserves
per-term extrema and that a strict k-th-score cutoff excludes every matching
row in the skipped range. Its cost model counts at most three copied nodes
per selected B+ tree level. Each term edit can select a different path.

The Rust posting owner maintains document count, total length, and term
document frequency on the disclosed Source image. Ranking starts with one
frontier node per matching term. The Quint model uses two fixed row ranges
and prioritizes their bounds. It models the selected branch lineage and the
commitment's inputs. The Verus checks exercise the bounded page append,
admission predicates, copied path cost, and saturating cutoff arithmetic.

`PersistedPages.lean` checks a wire append bound and rejects foreign lineage.
The Rust codec authenticates each bounded posting or document payload against
the ordered digest roster. Relational checkpoint capture, lazy Directory
readmission, and public disclosure certification remain open work.

## Release-mode posting engine measurement

The 100,000-document court ran on an Apple M5 Ultra with a dedicated target
directory, eight build jobs, and Nextest limited to four jobs. One retained
snapshot was held across 1,000 document updates. The ranking trial used 1,000
top-10 reads against the skewed, decoded posting image. Timings use WORTH's
monotonic clock.

| Measurement | Result |
|---|---:|
| Update p50 / p99 | 1.541 µs / 2.750 µs |
| In-memory authenticated page readmission | 16.439 ms |
| Top-10 BM25 p50 / p99 | 2.000 µs / 2.667 µs |
| Process RSS with retained snapshots and sealed pages | 54,800 KiB |

The readmission measurement starts with sealed bytes already in memory.
