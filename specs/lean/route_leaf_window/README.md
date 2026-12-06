# Selected routes of a copied page from the previous descent's leaf window

`RouteLeafWindow.lean` models how a commit appending to the published tail
page answers the selected routes of the records already on that page
(`worth-store/src/physical_runtime/record_serving/access/manifest_routing/`,
`route_descent.rs` and `reader/selected_inline_route.rs`).

`specs/lean/route_path_descent` already removed the block reloads: a kept
`RoutePath` loads each block of a page's path once. Every record still
descended, though: a partition point per branch level and a binary search
in the leaf, for about 70 records per commit in the `--release` commit probe.

Now each descent that ends at a leaf also keeps its window (`LeafWindow`):
the common range of every reference it visited, the root's included, and the
leaf entry after the one it found. `locate_along` answers a later record
inside the window from the held leaf. It tries the entry at `next` first,
which is the next record of a page read in order, then falls back to one
binary search. Any other record descends along the path and replaces the
window. A refused load or a descent that ends at a branch with no matching
child leaves no window. A window only answers under the root its descent
started from.

The window intersects every reference it visited, not only the leaf's own.
Admission checks sibling order (`pair[0].last < pair[1].first`) rather than
parent-child nesting, so a leaf can be wider than its parent's reference;
`mutant_child_window_is_caught` shows a window taken from the child
reference alone routes a record the root does not hold.

## Run

```
python tools/lean/run_lean.py check specs/lean/route_leaf_window/RouteLeafWindow.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib route_descent
```

Expected: `Lean kernel audit PASSED` and `0 changed`.

## Theorems

| Theorem | Property |
|---|---|
| `pick_eq_some_iff` | on an admitted branch the clamped partition point picks the one child whose range holds the record |
| `walk_window_bounds` | a descent's window lies inside every range it started from |
| `windowed_eq_descent` | every record inside a descent's window descends to the same leaf, so the held leaf's answer is the descent's |
| `lookupAt_eq_lookup` | trying the entry after the last answered one first never changes a strictly increasing leaf's answer |
| `runAlong_eq_runFresh` | for every record sequence, answering along a windowed path equals one descent per record, refusals included |
| `one_descent_per_window` | records inside the first record's window descend once in all |
| `vector_wide_leaf`, `vector_deep_window`, `vector_shared_leaf_descends_once`, `vector_between_children_leaves_no_window` | the scenarios of `route_descent/tests/window.rs`, with the same answers |
| `mutant_child_window_is_caught` | a window from the last child reference alone routes 8 from a leaf wider than its root `2..=7` |

## Rust courts

`route_descent/tests/window.rs`:

- `a_windowed_path_answers_every_record_exactly_as_a_fresh_descent`: every
  probe in three orders, present, absent, between and beyond the leaves.
- `a_leaf_wider_than_its_root_reference_answers_only_inside_the_root_range`
  and `the_window_intersects_every_reference_of_a_deep_descent`: the window
  is the common range of every reference visited.
- `records_inside_the_window_descend_once_and_count_only_the_leaf_search`:
  two loads, one descent and fewer counted comparisons than fresh descents.
- `a_failed_load_clears_the_window_and_later_records_descend`,
  `a_record_between_children_leaves_no_window`,
  `a_window_never_answers_under_another_root`.

## Measured

`--release` commit probe (`commit_probe`, 64-byte records, 2,000 commits, 10
alternating pairs, medians): the lookup loop of `remap_existing_page_records`
(block loads included) fell from 6.4 to 4.3 µs per commit at one record and
from 7.1 to 4.3 µs at ten; the whole stage from 10.2 to 7.9 µs and from 10.8
to 8.1 µs. Allocations are unchanged.
