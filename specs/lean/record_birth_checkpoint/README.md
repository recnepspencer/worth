# One checkpoint per run of row columns in a record birth

`RecordBirthCheckpoint.lean` models how a funded record birth
(`RecordArena::append_reserved_slot_using`,
`worth-relational-storage/src/storage/substrate/record_arena/arena/slot_lifecycle/birth.rs`)
admits the nodes of the twelve row columns it appends.

`node_memory::scoped` (#911) made every persistent write open at most one
checkpoint, but a birth still issued twelve separate column writes. Each
column whose push needs a node ran its write once without a checkpoint,
stopped at the first reservation, opened its own checkpoint and ran again.
A birth into a fresh partition, or the first birth into a shared overlay
page, therefore paid twelve deferred attempts and twelve checkpoints for its
row columns. Every Relational commit that creates a record pays this. The
Query parity workload creates one per commit.

The birth now writes each run of consecutive row columns inside one
checkpoint (`node_memory::shared`; `SharedColumn::push_value_in` and
`push_in` push in the enclosing scope). There are two runs: the four columns
before the history column and the eight after it. The two slot-directory
`scoped` writes (`logical_by_physical` and `physical_by_logical`), the
standalone history admissions (`reserve_for_request` and
`from_dense_values_for_request` / `bulk_bootstrap`), and the presence bits
(`scoped`) keep their own admissions. Admissions keep their order, and each
is made under exactly one open controller, as before.
Nesting everything in one scope would charge two controllers to the history
column's nodes. Hoisting the history column out of the way would reorder
admissions. The model kills both mutants.

The model proves:

- `nodes_same`: the two placements make the same node admissions in the
  same order.
- `same_admissions`: when every run needs a node, every admission, the first
  refusal with its exact request, and the retained total are unchanged.
- `same_outcome`: for any birth, a run that needs no node keeps only its
  controller. Before the history column, that controller is implied by the
  history admission. After it, the history admission left room for it. The
  birth therefore succeeds exactly when it did, with the same retained total.
- `ctls_new_birth`, `ctls_old_birth`, `attempts_eq`: the runs open two
  `node_memory::checkpointed` scopes whatever their column count, instead of
  one per column that needs a node, and each column write runs once instead
  of twice. Standalone history admissions do not enter
  `node_memory::checkpointed` and contribute `0` to `ctls`.

Concrete vectors check both `freshBirth` (`2` slot-directory + `2` shared
runs + `1` presence bitset = `5` `node_memory::checkpointed` scopes vs `15`
before, plus both sides of its refusal boundary) and `uniquePopulatedBirth`
(`1` `physical_by_logical` + `2` shared runs = `3`, vs `1` before).
The Rust courts are in `record_arena/values/metadata/tests.rs`, the existing
court for funded births:

- `record_birth_checkpoints_stay_constant_from_one_to_ten_times_the_population`:
  a fresh arena and shared overlays of 33 and 330 rows each open `5`
  `node_memory::checkpointed` scopes per birth (`2` slot-directory + `2`
  shared runs + `1` presence bitset; base `birth.rs` measures `15`), and a
  unique-owner 33-row arena opens `3` (`physical_by_logical` + `2` shared
  runs). These match the model's `freshBirth` and `uniquePopulatedBirth`
  vectors.
- `funded_birth_writes_the_ordinary_row_and_refunds_every_node_on_drop`:
  on fresh and cloned overlays of 33 and 330 rows, produces the same content
  digest as an unfunded birth, leaves the base arena unchanged, and refunds
  every charge when the overlay is dropped.
- `cancelled_birth_refuses_before_any_column_and_charges_nothing` and
  `starved_birth_keeps_its_typed_memory_cause_and_leaks_no_charge`: the
  negative twins, exercising mid-run column starvation on a cloned 33-row
  shared overlay so `reserve_retained_memory_in_stage` refuses inside
  `node_memory::shared` with exact `Cause::PolicyMemoryExhausted`, zero
  leaked charge on drop, and an unchanged base arena.

## Measured

Release builds of `693272b34c` and this change. The test timed one funded
birth (`write_reserved_slot_for_request`) into a fresh arena and into shared
overlays of 1,000 and 10,000 rows. Each run made 20,000 births, and runs
alternated base and new for 10 pairs. Figures are medians over the pairs, in
µs:

| rows   | base p50 / p95 / p99 | new p50 / p95 / p99 | p50 change | new faster |
| ------ | -------------------- | ------------------- | ---------- | ---------- |
| fresh  | 8.35 / 10.85 / 14.35 | 5.55 / 7.65 / 8.95  | −2.80      | 10/10      |
| 1,000  | 13.15 / 16.95 / 22.70 | 10.10 / 13.55 / 17.25 | −3.05   | 9/10       |
| 10,000 | 15.05 / 19.95 / 27.70 | 12.05 / 15.75 / 19.25 | −3.00   | 9/10       |

The unfunded birth is the control and did not change (1.30 / 4.80 / 6.00 µs
p50 on both). Funding a birth cost about 7 µs over an unfunded one before
and costs about 4 µs now.

Checkpoints are allocation-free since #913, so allocations per commit do not
change. The Query `single_row_update` parity probe (`--durability normal`,
400 measured ops, 6 alternating pairs) measured 3,352.5 vs 3,353.0
allocations and 1.286 MB vs 1.286 MB per op at 1,000 rows, and 3,414.5 vs
3,414.5 allocations and 1.315 MB vs 1.315 MB at 10,000 rows. Final
checksums were identical. Its whole-commit latency moved by hundreds of µs
in either direction from run to run. That swing is far larger than this
change, so no whole-commit gain is claimed.

## Run

```
python tools/lean/run_lean.py check specs/lean/record_birth_checkpoint/RecordBirthCheckpoint.lean
python specs/proof_mirror_check.py
```
