# Signal read settlement and streamed canonical digests

`SignalReadSettlement.lean` models two hot-path cuts in `worth-signal`.

## Runtime read

`SignalRuntime::read` settles every member of the target's requested
dependency closure as a direct target (so on-demand producers settle) and
repeats until a pass executes nothing (evaluation can discover dependencies).
On master each pass planned every member as its own single-target plan, and a
final pass re-planned every member only to confirm that nothing ran: a clean
two-node read cost two planner passes and about 176 allocations; a dirty one
cost four.

Now each pass classifies the closure first (`classify_requested_closure`). The
planner includes a node exactly when it is not clean or a dependency it cares
about is included. The closure holds every node above the target, so when all
members are clean no member is included and a planner pass would schedule
nothing; the read returns after the temporal admission that pass would have
run. Otherwise it plans the whole closure as one multi-target pass.

A node the planner refuses (a `RelationalSnapshot` requirement) is never
evaluated, so it is never clean: a settled closure cannot contain it and the
planner still refuses it, before any evaluation.

## Canonical digest

`canonical_digest` serialized to a `Vec`, hashed it, then rendered each of the
32 digest bytes with its own `format!` string. It runs eleven times in every
transaction's reconstructability record. It now streams the JSON into the
hasher (`serde_json::to_writer`) and renders with
`CanonicalDigestId::render_hex` into one preallocated string. Retention
compaction's private copy of the streaming writer is deleted in favour of it.

## Run

```
python tools/lean/run_lean.py check specs/lean/signal_read_settlement/SignalReadSettlement.lean
python specs/proof_mirror_check.py
cargo test -p worth-signal --lib -- canonical_digest streamed_policy_provenance
cargo test -p worth-court-signal-owner-services --test worth_court_signal_owner_services -- runtime_read_settlement
```

## Theorems

| Theorem | Property |
|---|---|
| `settled_closure_not_required`, `settled_closed_set_not_required` | a settled closure has no required member at any discovery depth |
| `settled_closure_schedules_nothing` | a planner pass over a settled closure schedules no task |
| `readNew_eq_readOld` | for every pass function, the shortcut returns what the old loop returns, with no more planner passes |
| `settled_read_plans_nothing` | a settled read plans zero passes where the old loop planned one |
| `vector_dirty_ancestor_*` | the scenario of `read_settles_a_dirty_ancestor_above_a_clean_target` |
| `mutant_target_only_is_caught` | classifying by the target's own state would return a stale value there |
| `streamed_eq_buffered` | absorbing the writes one at a time equals hashing their concatenation |
| `hexNew_eq_hexOld`, `hexNew_allocates_once` | one string renders the same digits with one allocation instead of 33 |

## Outside the model

That one multi-target plan reaches the graph that per-member plans reached is
planner semantics. The differential Rust test
`read_matches_member_by_member_settlement_of_the_requested_closure` compares
versions, states and evaluation counts of every node against member-by-member
settlement through `evaluate_with_plan`, across changed and unchanged source
values on a diamond with on-demand members.
