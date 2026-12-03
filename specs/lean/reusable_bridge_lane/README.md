# Reusable Bridge request lanes

`ReusableBridgeLane.lean` models the one stateful reuse boundary in the
warm-commit allocation cut that removes per-commit Signal runtime construction
(sqlite-speed-commit-engine). The cut's other changes hold no state across
calls and need no model: aspect and field keys, field paths, mask path slices
and Signal policy digests and names share one immutable allocation between
clones, and mask canonical entries spell their unchanged loci with fewer
temporaries (known-answer tests in `worth-foundational`).

- **Request lanes**
  (`worth-runtime-bridge/src/signal_runtime/idle_lanes.rs`,
  `signal_runtime/declarations.rs`, `execution_basis/managed_declaration.rs`).
  Signal execution is runtime-affine, so every commit forks a managed request
  lane that owns a Signal runtime while it serves the commit. Each fork built
  a new runtime and declared a resource node named after the attempt, about
  440 allocations per commit. An atomic request now declares one lane-level
  node while that node carries no live request; a concurrent atomic request on
  the same runtime keeps its own per-attempt node, as every atomic request once
  did. The installed Bridge keeps at most four idle lane states. A lane's state
  returns there only from its custody's last owner and only when it is
  verifiably idle: not poisoned, with a runtime that is not sealed, no pending
  observation detach, no live request, a last request that was fulfilled, no
  declaration, node or observer beyond the shared one, fewer than 64 leases
  served and less than 64 retained request records. Anything else is dropped
  as an unpooled lane always was.

## Run

```
python tools/lean/run_lean.py check specs/lean/reusable_bridge_lane/ReusableBridgeLane.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed ranges among this
model's mirror pins.

## Theorems

| Theorem | Property |
|---|---|
| `retained_iff` | a lane state is retained exactly when every idle fact and bound holds |
| `lend_idle`, `fresh_idle` | an acquired state starts cleanly idle: nothing a finished request held reaches the next |
| `clean_run_equiv_fresh` | a clean atomic run on a lent state shows its request what a fresh `fork_managed_request_lane` state shows |
| `pooled_only_if_clean`, `live_never_pooled`, `unsettled_never_pooled`, `foreign_never_pooled`, `poisoned_never_pooled` | busy, refused, aborted, dirty or poisoned states never return (fail-closed) |
| `lend_keeps_clean`, `release_keeps_clean`, `release_bounded`, `trace_invariant` | the invariant and the pool bound survive any interleaving of lends and releases, whatever a lane did on loan |
| `pooled_state_bounded`, `trace_bounded` | over arbitrarily many commits a pooled state holds at most one declaration and bounded history; the pool at most four states |
| `release_vector` | decided rule replayed by `release_retains_only_verifiably_idle_lanes_within_bounds` |
| `commit_vector` | 199 sequential commits borrow the idle state with leases `commit % 64`, replayed by `sequential_atomic_lanes_reuse_one_idle_state_with_bounded_declarations_and_history` |
| `refusal_vector` | aborted, busy, managed and held lanes return nothing; six concurrent lanes leave the pool at its bound; replayed by `lanes_that_are_not_verifiably_idle_are_never_pooled` |
