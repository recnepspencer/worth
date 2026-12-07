# WAL group commit

`GroupCommitBounds.lean` models the bounded-window WAL group commit of
concurrent ordered-journal bundles
(`worth-store/src/physical_runtime/ordered_journal/publication/group_commit/`).
A bundle that finds another bundle's leader writing queues behind it; the next
leader takes a FIFO cohort of at most `max_batch_bundles` queued bundles within
`max_batch_bytes`, admits each member against the batch the members before it
built, and publishes every admitted member in one WAL member under one barrier.
A bundle above the group byte budget can lead a cohort by itself within the
physical append limits.
A tail append names no position. The leader positions it after the batch's
last entry of its journal, or after the durable head. This avoids position
conflicts while preserving the ordinary capacity and publication checks.
A member whose entries interact with an earlier member of the batch is deferred
to the next cohort and judged there against the durable state this cohort
produced; a leader's release, normal or unwinding, answers every member it took
and promotes the queue's head.

## Run

```
python tools/lean/run_lean.py check specs/lean/group_commit/GroupCommitBounds.lean
python specs/proof_mirror_check.py
python tools/quint/run_quint.py check specs/quint/store_group_commit/group_commit.qnt \
  group_commit Safety --samples 10000 --steps 12 --verify 8
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `strictest_durability_honored` | the cohort barrier is at least as strong as every member's requested durability |
| `uniform_cohort_durability` | a uniform cohort of any size keeps its common durability |
| `strict_request_requires_a_full_barrier`, `strict_request_overrides_checkpoint_cadence` | an admitted strict request requires full synchronization at every Store floor |
| `barrier_reports_power_loss_when_it_is_not_weaker`, `weaker_barrier_reports_ordering` | the default barrier reports the durability supplied by the selected media |
| `members_report_shared_barrier` | every published member reports the achieved durability of the cohort's one WAL group |
| `take_bound`, `take_head`, `take_split`, `take_byte_bound`, `an_oversized_head_rides_alone` | a cohort takes a FIFO prefix within the bundle and byte caps. An oversized head rides alone |
| `one_shared_wal_member`, `admit_steps` | one planning step per member and one WAL member when any member is admitted |
| `no_poisoned_sibling` | a member that is not admitted leaves every sibling's verdict exactly as in the cohort without it |
| `head_never_deferred` | the head of a cohort is judged against durable state alone, so each cohort settles its head |
| `cohort_linearizable` | the admitted members, replayed one at a time against durable state, are each admitted: a sequential FIFO history |
| `racing_writer_refused_after_winner`, `conflict_vector` | two writers racing for one position: the first appends, the second is deferred and then refused against the durable winner; the decided vector is the Rust court `a_racing_writer_in_a_cohort_is_refused_without_poisoning_its_peers` |
| `tail_member_accepted`, `tail_cohort_all_accepted` | a tail append positioned by its leader passes the position check against every modeled durable state and batch |
| `tail_positions_consecutive`, `tail_cohort_consecutive`, `tail_vector` | a cohort of tail appends to one journal commits positions `head + 1 .. head + n` in queue order; the decided vector is the Rust court `one_cohort_carries_sixteen_tail_appends_at_consecutive_positions_under_one_barrier` at four writers |
| `pre_guessed_tail_conflicts` | writers that each guess the observed head plus one race: one appends, the rest are deferred and then refused, which tail assignment removes |
| `deferred_tail_repositions_after_failed_cohort` | a deferred append drops the position assigned against an uncommitted predecessor and takes the durable successor in its next cohort |
| `settled_ticket_is_answered_and_needs_no_unwind_answer`, `release_answers_every_taken_follower`, `release_never_strands` | settlement removes an answered ticket from the outstanding list, and a released or unwinding leader answers remaining taken followers and hands off to the queue head |

## Mutants

| Mutant | Killed by |
|---|---|
| the cohort flushes at its leader's durability | `downgrade_mutant_violates` |
| each member counts as its own WAL group | `per_member_ordinal_mutant_overclaims` |
| one refused or deferred member aborts the whole cohort | `poisoning_mutant_violates` |
| the release forgets the members it took | `forgetful_release_mutant_hangs` |
| a deferred append keeps its old assignment after its predecessor fails | `deferred_tail_repositions_after_failed_cohort` |

## Runtime conformance

The Directory Store's configured durability is the floor. A newly admitted
bundle can request a full flush via `requiring_full_sync()`. The leader folds
that requirement over the admitted bundles before submitting their shared WAL
member. Existing entries resolve without writing another member. Relational
commits still publish through their led staging path.

The contention court (`group_commit/contention/`) runs sixteen OS threads
against one journal on a Directory World Home: 20 rounds of 16 tail
appenders committing 25 entries each, and compare-and-set writers that retry
past each `PositionConflict`, every round under a 15 second watchdog that is
also each publication's deadline. After close and reopen every position
`1..=n` holds exactly its acknowledged payload.

The seeded court drives 256 schedules through the serving runtime. It compares
FIFO receipts and committed bytes against an anchor oracle and counts full
syncs at the media boundary. To export its observations and validate both
models, use a fresh trace directory and run the following with the Store build
environment configured.

```sh
export WORTH_DST_TRACE_DIR="$(mktemp -d)"
python3 scripts/application_build.py cargo nextest run -j 4 --release \
  --manifest-path workspaces/worth-store/Cargo.toml \
  -p worth-store-court-application -E 'test(seeded_fifo_schedules)'
python3 tools/quint/run_quint.py trace specs/quint/store_group_commit/GroupCommitTrace.qnt \
  "$WORTH_DST_TRACE_DIR"/*.itf.json
python3 specs/lean/group_commit/replay_observations.py "$WORTH_DST_TRACE_DIR"
```

The [Quint protocol](../../quint/store_group_commit/group_commit.qnt) separately
checks pre-admission expiry and unwinding. Its four mutants remove promotion,
isolation, FIFO and follower settlement respectively.

## Performance court

The release court uses independently advancing journal anchors for eight
concurrent writers and pairs the default with the one-bundle policy on the
same Store path. It reports committed TPS, full media syncs, and uncontended
p50 latency. The SQLite runner uses warmed WAL FULL connections on the same
filesystem and evaluates the release thresholds. On macOS it enables
`fullfsync` for the durability comparison, matching `File::sync_all`
(`F_FULLFSYNC`), and reports SQLite’s default WAL FULL settings separately.

```sh
python3 scripts/application_build.py cargo nextest run -j 4 --release \
  --manifest-path workspaces/worth-store/Cargo.toml \
  -p worth-store-court-application -E 'test(concurrent_writers_8)' \
  --run-ignored only --success-output final > /tmp/wal-group-commit-bench.log 2>&1
python3 scripts/bench_wal_group_commit.py /tmp/wal-group-commit-bench.log
```
