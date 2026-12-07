# Sliced checkpoint reclamation: one short writer hold per slice

`ReclaimSliceBounds.lean` models how `reclaim::after_checkpoint` spends one
checkpoint's reclamation budget (`checkpoint/reclaim/schedule.rs`) and the loop
that runs each slice under its own Home journal writer hold
(`checkpoint/reclaim.rs`).

Before this change one `excluding_home_journal_writers` call wrapped every
round, so foreground commits waited for the whole pass: 2.4–3.2 s in
`--release` 2,000-commit runs, almost all of it 32 sealed-generation repacks.
Now each hold runs one slice (one repacked generation, one extent move, or a
reclaim pass of at most 8 artifacts), and commits take the writer between
slices. The per-checkpoint ceiling is unchanged: 2 rounds of 16 repacked
generations, 64 extent moves and 4 reclaim passes of 64 artifacts and 64 MiB.
The trailing repack checkpoint of each round takes no writer hold at all: it is
a fuzzy Store checkpoint that orders WAL-first installs behind its own install
fence, as the Home checkpoint does, so holding the writer only stalled commits
for its whole writeback. A repack slice holds the writer only for its root
step. Its selection scan, and the covering checkpoint when its generation is
not yet covered, run first without the writer (`prepare_slice`), and a
selection that names no generation takes no hold (`Step.holds`;
`specs/lean/reclaim_writer_hold` proves what the held repack runs).

The Store passes are abstracted to what the schedule reads: the count each
pass reports, its end, and the bytes a reclaim pass retired. `Budget` holds the
constants, so the mutants run the same model code with different parameters.

## Run

```
python tools/lean/run_lean.py check specs/lean/reclaim_slice_bounds/ReclaimSliceBounds.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `nextSlice_within_hold` | every slice the schedule names fits one hold: at most `SLICE_GENERATIONS`, `SLICE_MOVES`, or `SLICE_ARTIFACTS` artifacts within the pass byte window |
| `run_holds_within_hold` | every hold of every `after_checkpoint` run executes exactly one such slice, never a round |
| `start_inv`, `afterRound_inv`, `record_inv` | for any Store answer, a phase continues only below its ceiling, so no running total passes the round's (or pass's) ceiling |
| `nextSlice_within_remaining` | a slice never asks past what is left of its round's or pass's ceiling, and always asks for something |
| `full_slices_reach_the_monolithic_ceiling` | no debt laundering: with every slice spent in full, the sliced schedule requests exactly 2 × 16 generations, 2 × 64 moves and 2 × 4 × 64 artifacts over 224 holds, then ends |
| `reclaim_slice_bytes_are_the_pass_window` | a reclaim slice may spend whatever its pass has left of `PASS_BYTES`, so byte admission is the monolithic pass's |
| `repack_checkpoint_runs_without_writer`, `held_slices_are_all_but_the_repack_checkpoint` | the trailing repack checkpoint runs without a writer hold (a busy writer neither defers it nor is stalled by it); every other slice still holds the writer, and `boundary_stop_takes_no_hold` defers only a held slice. That fuzzy Store checkpoint orders installs behind its own fence (`specs/lean/unfenced_checkpoint_predrain`) |
| `ended_selection_answers_without_writer`, `selected_repack_waits_for_writer` | a repack slice whose unheld selection names no generation is answered with no hold, whether or not the writer is free; a selected generation still waits for the writer and is deferred by a busy one |
| `stopped_names_no_slice`, `stopped_answer_ends_after_one_hold` | a stopped request ends reclamation after the hold that saw it |
| `boundary_stop_takes_no_hold` | cancellation, or a writer still busy at the remaining wait, ends reclamation at the slice boundary without another hold |
| `execution_failure_propagates` | `Failure::Execution` leaves the loop from the hold that met it |
| `fatal_denial_propagates`, `fatal_denial_leaves_the_loop` | a retirement denial no later checkpoint clears fails reclamation; it is never deferred |
| `deferrable_denial_ends_the_round` | `Absent`, `Protected`, `Waiting` and `ArenaIndexCapacity` end the round and stay charged |
| `idle_round_is_last` | a round that neither repacked nor evacuated is the last |
| `mutant_monolithic_hold_exceeds_the_hold_bound` | a schedule whose slice is a whole phase breaks the per-hold bound |
| `mutant_shrunk_total_misses_the_ceiling` | halving the round's repack ceiling misses the monolithic ceiling |
| `mutant_blind_deferral_swallows_fatal_denials` | deferring every denial turns a fatal denial into a deferral |
| `vector_idle`, `vector_progressing_round`, `vector_fatal_after_new_pass`, `vector_stopped_mid_round` | decided vectors replayed by `schedule_reproduces_the_lean_model_vectors` against the real schedule |

## Conformance

The `proof-mirror:` pins cover the constants, `ReclaimSchedule` and the phase
transitions in `schedule.rs`, and the `after_checkpoint` loop, `prepare_slice`,
`run_held` and `continued` in `reclaim.rs`. `schedule_reproduces_the_lean_model_vectors` replays the four
vectors on the real `ReclaimSchedule`.
`full_slices_spend_exactly_the_monolithic_ceiling_one_short_hold_at_a_time`
checks the same totals (and the 224 holds) on Rust. The Rust tests kill the
same mutants: a monolithic slice fails the per-hold assertions, a shrunk
ceiling fails the totals, and deferring every denial fails
`only_denials_a_later_checkpoint_clears_are_deferred`.

The model does not cover how long a slice takes. One repacked generation is
the smallest step without changing Store, and in the `--release` runs a repack
hold took 80–370 ms (up to 874 ms in one cold run).
