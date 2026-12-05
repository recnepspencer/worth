# 32-way persistent columns: row-count-independent copy-on-write paths

`SharedColumnFanout.lean` models how `SharedColumn` (worth-relational-storage
`storage/substrate/shared_column`) addresses a carrier and how a first write
detaches one root-to-page path.

Before this change every branch had two children, so the path a first write
detaches was `log2(pages) + 1` nodes long. Each detached node costs one node
memory reservation, one `Arc` allocation and one page or child-array copy.
The `--release` commit profile showed it on every Relational commit: an entity
create pushes about fifteen `RecordArena` columns, and at about 64 allocations
per push at 1k rows (about 87 at 10k) `write_reserved_slot_for_request` took
about 1,000 allocations at 1k rows and about 1,400 at 10k. That is why commit
allocations grew with the live row count.

Branches now have 32 children (`fanout.rs`). The path is
`ceil(log32(pages)) + 1` nodes, which is three nodes for every column of 33 to
1,024 pages (1k to 32k rows). Pages stay 32 entries.

`Node` abstracts the tree to what addressing reads. A page maps an in-page
offset to an optional carrier, and a branch maps a child slot to a child.
`set` is `ColumnNode::detach` followed by `ColumnNode::set` along the selected
path, and its `steps` counts the nodes that path detaches or allocates.
`Geometry` holds the constants, so the `binary` mutant runs the same model code
with the replaced 2-way geometry.

## Run

```
python tools/lean/run_lean.py check specs/lean/shared_column_fanout/SharedColumnFanout.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED`, with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`, and zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `pagesBelow_eq_pow`, `branchLen_pos`, `pagesBelow_pos`, `split_inj`, `get_empty`, `get_zero`, `get_succ` | arithmetic and unfolding lemmas the theorems below use |
| `branchIndex_eq_digit`, `branchIndex_lt` | `branch_index`'s shift and mask is the base-32 digit of the page ordinal and always picks one of the 32 slots |
| `key_succ` | a root one level higher tells apart exactly one more digit |
| `key_inj` | inside the root's span, two indices share a carrier only if they are the same index |
| `set_steps` | TimeM: a first write detaches exactly `height + 1` nodes, whatever the column holds |
| `get_set` | a write is visible only at the carriers its root cannot tell apart from the written index; every other carrier reads as before |
| `set_is_flat_update` | functional equivalence: inside the span, `set` is the flat-sequence update `xs[i] := a` |
| `get_grow` | growing the root (old root becomes child 0) preserves every carrier in the old span |
| `push_target_addressable` | fail-closed growth: `push_using`'s growth test always makes the appended index addressable |
| `mutant_no_grow_aliases` | mutant: appending at `span h` without growing aliases index 0 and overwrites it |
| `heightFrom_le_add`, `heightFrom_le`, `heightForPages_le` | `height_for_pages` never goes past the least height that addresses the pages |
| `path_copy_at_most_three` | up to 1,024 pages (32,768 rows), every first write detaches at most three nodes |
| `fanout_fixture_heights` | vectors: the 1k- and 10k-row commit fixtures' columns (47 and 469 pages), plus 938 and 1,024 pages, all have height 2 |
| `mutant_binary_path_grows_with_rows` | mutant: the replaced binary tree detaches 7 nodes at 47 pages and 10 at 469 pages |

## Conformance

The `proof-mirror:` pins cover the geometry in `fanout.rs`, `ColumnNode::{get,
detach, set}` in `node.rs`, and the growth test in `SharedColumn::push_using`.

`geometry_reproduces_the_lean_model_vectors` replays the height vectors, the
binary mutant's path lengths and the digit form of `branch_index` against the
real geometry. The Rust tests kill the same mutants:

- `first_write_detaches_one_path_whose_length_is_independent_of_row_count`
  fails under binary geometry, which has heights 6, 9 and 10 for those columns.
- `appends_grow_the_root_only_at_fanout_boundaries` and
  `sparse_and_dense_edits_match_flat_sequence_and_report_exact_changes` fail
  if growth is skipped, because an aliased append overwrites index 0.

The court probe `warm_one_row_commit_allocations_are_row_count_independent`
checks the end-to-end consequence: from 1k to 10k live rows, warm one-row
commit allocations grow at most 1.10x.

The model does not cover how a write admits node memory. One write's
reservations now share one original-request checkpoint
(`node_memory::scoped`), and a write over an already-unique path opens none.
The custody tests check this against exact bills, including
`shared_growing_append_admits_each_new_node_once_in_one_checkpoint`.

The model does not count bytes. The exact bytes a detached path bills are
checked by `adoption_counts_actual_path_copies_without_cloning_values` and the
custody tests.
