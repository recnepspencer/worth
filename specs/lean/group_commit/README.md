# WAL group commit

`GroupCommitBounds.lean` models the bounded-window WAL group commit of
concurrent ordered-journal bundles
(`worth-store/src/physical_runtime/ordered_journal/publication/group_commit/`).
A bundle that finds another bundle's leader writing queues behind it; the next
leader takes a FIFO cohort of at most `max_batch_bundles` queued bundles within
`max_batch_bytes`, admits each member against the batch the members before it
built, and publishes every admitted member in one WAL member under one barrier.
A member whose entries interact with an earlier member of the batch is deferred
to the next cohort and judged there against the durable state this cohort
produced; a leader's release, normal or unwinding, answers every member it took
and promotes the queue's head.

## Run

```
python tools/lean/run_lean.py check specs/lean/group_commit/GroupCommitBounds.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `strictest_durability_honored` | the cohort barrier is at least as strong as every member's requested durability |
| `uniform_cohort_durability` | with the Store's one declared durability, a cohort of any size flushes at exactly that durability |
| `members_report_shared_barrier` | every published member reports the achieved durability of the cohort's one WAL group |
| `take_bound`, `take_head`, `take_split` | a cohort is a FIFO prefix of the queue with 1..`max_batch_bundles` members; the head always rides |
| `one_shared_sync`, `admit_steps` | one planning step per member and exactly one WAL sync when any member is admitted |
| `no_poisoned_sibling` | a member that is not admitted leaves every sibling's verdict exactly as in the cohort without it |
| `head_never_deferred` | the head of a cohort is judged against durable state alone, so each cohort settles its head |
| `cohort_linearizable` | the admitted members, replayed one at a time against durable state, are each admitted: a sequential FIFO history |
| `racing_writer_refused_after_winner`, `conflict_vector` | two writers racing for one position: the first appends, the second is deferred and then refused against the durable winner; the decided vector is the Rust court `a_racing_writer_in_a_cohort_is_refused_without_poisoning_its_peers` |
| `release_answers_every_taken_follower`, `release_never_strands` | a released or unwinding leader answers every taken follower and either empties the queue or promotes its head |

## Mutants

| Mutant | Killed by |
|---|---|
| the cohort flushes at its leader's durability | `downgrade_mutant_violates` |
| each member counts as its own WAL group | `per_member_ordinal_mutant_overclaims` |
| one refused or deferred member aborts the whole cohort | `poisoning_mutant_violates` |
| the release forgets the members it took | `forgetful_release_mutant_hangs` |

## Scope

`StoreCommitDurability` is one declaration per Store, so every member of a
production cohort requests the same durability; `strictest_durability_honored`
states the general bound and `uniform_cohort_durability` the instance the Rust
runtime realizes. Home's own commits are serialized above this layer by
Relational's single canonical position stream, so the concurrent door is
`OrderedJournalBundle::publish_after_writer`. The Rust concurrency courts
under `worth-store-court-application/.../wal_first_commits/group_commit/` and
the queue unit tests in `group_commit/queue_tests.rs` check the realization.
