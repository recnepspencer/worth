# Coupled Store storage budget

`StoreBudgetEnvelope.lean` models `StorageBudgetEnvelope::validate`
(`worth-store/src/physical_runtime/admission/budget.rs`, issue #1008). Store
admission validates the six storage budgets together, before any file is opened
or created, so chunking, WAL append, WAL segment rollover, checkpoint
triggering, hard WAL backpressure and the resident frame cache can never
disagree mid-commit. The envelope's fields are private; `validate` (or the
compile-time validated `DEFAULT`) is the only constructor.

The coupled inequalities:

1. `64 KiB <= max_chunk_bytes <= wal_append_limit_bytes <= wal_segment_bytes / 2`
2. `checkpoint_trigger_wal_bytes >= wal_segment_bytes`
3. `hard_wal_backpressure_bytes >= checkpoint_trigger_wal_bytes + wal_segment_bytes`
4. `frame_cache_bytes >= 4 * max_chunk_bytes`

Rust forms the two compound bounds in `u128`, so for `u64` fields each Rust
comparison is the natural-number comparison the model uses.

## Run

```
python tools/lean/run_lean.py check specs/lean/store_budget_envelope/StoreBudgetEnvelope.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

- `validate_sound`, `validate_complete`, `accepted_iff_coupled`: `validate`
  accepts exactly the configurations satisfying all four inequalities, and the
  accepted envelope is the declared configuration.
- `accepted_positive`, `accepted_chunk_lt_segment`, `accepted_trigger_lt_hard`,
  `accepted_working_set_le_hard`: an accepted envelope is strictly positive,
  its chunk is smaller than a segment, its checkpoint trigger is below the hard
  backpressure bound and its `4 * chunk` working set fits under that bound.
- `accepted_no_overflow`: for `u64` inputs neither compound bound of an
  accepted envelope leaves `u64`.
- `denied_*_iff` (six): each typed denial is returned exactly when its
  inequality is the first one violated in check order.
- `rejected_of_not_coupled` and `rejects_*` (six): violating any single
  inequality is refused.
- `default_accepted`, `tight_accepted`, `vector_*` (six): decided vectors the
  Rust unit tests in `admission/budget/tests.rs` replay: the Store defaults,
  the all-equalities budget, and each one-byte violation with its denial.
