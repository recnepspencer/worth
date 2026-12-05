# Allocation-free scope setup on a request's hot native entries

`ExecutionScopeAllocs.lean` models the four places where a warm
`ExecutionRequest` scope (`run_native_with_checkpoint`, `run_native`,
`reserve_retained_memory`, and every native scope a commit opens) used to
allocate, and proves that each cut leaves every control decision unchanged.

| Path | Before (`ca2a78f2a5`) | After |
|---|---|---|
| Top-level run counters (`RunLimits::for_run_with_activity`) | `Arc::new(WorkerActivity)` + `Arc::new(PhysicalActivity)` per run | reused from the thread's vacated cells (`backend/meter/activity_cell.rs`) |
| Serial ledger step (`SerialMemoryBudget::resize`) | lock-order `Vec` + guard `Vec` per step (two steps per reserve/release) | one ledger is checked and updated in place (`authority/memory/lineage.rs`) |
| Nested serial memory lineage (`within_parent`) | `to_vec` + `Arc<[_]>` per nested scope | a parent the child already holds shares the child's lineage |
| Nested serial cancellation (`CancellationLineage::with_request`) | one link `Arc` per nested scope of the same request | the request already at the head adds no link |

A reused activity cell is vacated only by its last holder, kept within a bound
of 32 per thread, and reset whole before reuse. Plain shares (prepared
tickets, certification) never vacate, so pointer comparisons they make keep
their meaning. The framework bytes a top-level run charges for its cells are
unchanged.

## Run

```
python tools/lean/run_lean.py check specs/lean/execution_scope_allocs/ExecutionScopeAllocs.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed ranges among this
model's five mirror pins.

## Theorems

- Activity cells: `fresh_counters_are_fresh`, `fresh_independent_of_pool`,
  `report_independent_of_pool`, `release_bounded`, `shared_cell_not_vacated`,
  `live_cell_never_reissued`, `release_independent_of_outcome`,
  `warm_fresh_allocates_nothing`, `cell_vector`.
- Serial ledgers: `resize_equiv`, `refusal_changes_nothing`,
  `single_ledger_allocates_nothing`, `ledger_vector`.
- Ledger merge: `foldl_covered`, `join_equiv`, `covered_join_allocates_nothing`.
- Cancellation: `with_request_observes_the_same_cancellation`,
  `with_request_same_sources`, `with_request_same_inherited`,
  `nested_same_request_allocates_nothing`.
- Controls: `scope_outcome_equiv`, `warm_scope_allocates_nothing`.
- Mutants: `mutant_no_reset_leaks`, `mutant_shared_vacate_reissues`,
  `mutant_head_only_admits_past_the_parent`,
  `mutant_ignoring_held_refuses_a_shrink`,
  `mutant_always_shared_drops_the_parent`,
  `mutant_skip_all_misses_a_distinct_cancellation`.

## Rust courts

- `crates/worth-execution/src/backend/meter/activity_cell/tests.rs` replays
  `cell_vector`.
- `crates/worth-execution/src/authority/memory/lineage_tests.rs` replays
  `ledger_vector` and the covered merge.
- `crates/worth-court-execution/.../execution/checkpoint_allocations/` pins zero
  allocations per warm call (`pinned.rs`) and the negative twins (`twins.rs`).
