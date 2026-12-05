# Posted WAL-commit settlements on the physical Signal owner

`SignalSettlementLane.lean` models how Store's physical Signal owner settles
the work of a WAL commit.

## The change

The physical Signal graph lives on one owner thread. On master a WAL commit
made two blocking round trips to that thread per physical work item: one to
request admission before the effect, one to settle it after. A commit of
`n` WAL frames and its barrier therefore waited on `2 (n + 1)` round trips.

A request must stay a round trip: the frame's write and the barrier's sync
both need Signal readiness first, and the barrier is declared from the
appended frames, so the two requests cannot share one handoff. A settlement
only reports an effect that already happened, and nothing on the commit path
reads its outcome. The WAL frame and barrier executions now post their
settlement on a bounded FIFO settlement lane and continue. The worker applies
the whole lane as one completion batch after it dequeues any command and
before it applies it, and again before it sleeps. Outcomes are harvested in
posting order by the next execution's derived-state reconciliation, so their
causal records and reconciliation obligations are those of master.

## Run

```
python tools/lean/run_lean.py check specs/lean/signal_settlement_lane/SignalSettlementLane.lean
python specs/proof_mirror_check.py
cargo test --release --manifest-path workspaces/worth-store/Cargo.toml -p worth-store-court-application --test worth_store_court_application -- signal_settlement_lane
```

## Theorems

| Theorem | Property |
|---|---|
| `runSeq_state`, `runSeq_outcomes` | settling distinct identities one at a time determines each outcome and final status pointwise, whatever the order |
| `batch_eq_seq` | Signal's sorted completion batch equals settling one at a time in posting order |
| `lane_observes_like_sync` | every command observes under the lane exactly what it observed when each settlement was its own round trip |
| `vector_sync_observes_retired`, `mutant_idle_only_drain_is_caught` | a worker that drained the lane only when idle would let a command see a settled request still in flight |
| `commit_round_trips` | a commit of `n` frames and one barrier waits on `n + 1` round trips instead of `2 (n + 1)` |
| `vector_groups_1_3_2` | the court test's groups make 9 round trips instead of 18 |

## Conformance

`wal_commits_hand_the_signal_worker_only_their_admissions` commits groups of
one, three and two members through the real WAL append and barrier path and
asserts that the route commands handed to the worker equal the Signal request
admissions (9; master hands it 18), and that in-flight, locality, graph node,
invalidation and clock readings return to the settled baseline.
`posted_wal_settlements_commit_their_derived_completions` checks that every
posted settlement is recorded as a committed Signal completion once harvested.

## Outside the model

The model treats Signal completion as a per-identity status update; the
production batch path (`record_settlement_batch`) has been in use by batched
physical execution and classifies duplicates and denials the same way as the
single path. Ordering relies on the happens-before between a post and any
later enqueue, which the lane and route mailbox mutexes provide.
