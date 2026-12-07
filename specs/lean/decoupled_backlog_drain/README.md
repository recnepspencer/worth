# The backlog drainer runs beside the checkpoint

`DecoupledBacklogDrain.lean` models how a Home's background upkeep publishes
the WAL-first committed backlog in `workspaces/worth-store`
(`worth-store-application` `checkpoint/maintenance/background.rs`,
`checkpoint/maintenance/background/backlog_drain.rs`).

## Change

Before this change one persistent upkeep thread did two jobs. It held the
serving runtime's drain delegation and published the backlog at the soft bound,
and it ran due checkpoints. A checkpoint occupies that thread for about 3 s:
`prepare_attempt` captures and encodes the World, Signal and Native sections,
and selection, acknowledgement, completion and reclamation follow. Only
`physical_start` (admission through `execute`) holds the install fence. While
the thread ran a checkpoint nothing drained the backlog. Foreground commits
kept installing, the backlog reached the hard bound, and commits published it
inline (`WFDUE`) or fell back to per-commit publication when the dirty-frame
headroom could not hold their planned frames (`WFPLAN`).

Now `BackgroundUpkeep::start` starts a second Home-owned thread, the backlog
drainer, before the upkeep thread. The drainer holds the delegation. A commit
whose backlog reaches the soft bound calls `UpkeepSignal::request_drain`,
which takes one lock and sends one notify. The drainer then publishes the
backlog with `ServingPhysicalRuntime::publish_committed_backlog`, whatever
phase the upkeep thread is in. An upkeep cycle still publishes a backlog it
finds due before its checkpoint, so a stopped publication is terminal for
upkeep whichever thread meets it first.

The two threads share one `UpkeepState`: one lock, one health record and one
retirement. A terminal failure on either thread ends both. Retirement stops
and joins both. The upkeep thread publishes its own exit only after the
drainer has exited and released the delegation, so a writer that observes the
exit finds commits publishing the backlog inline again. The drainer keeps only
a weak serving runtime between turns. Its stack is billed in the Home's
maintenance control memory beside the upkeep thread's.

This is sound for three reasons:

* Publication safety beside every checkpoint phase is
  `UnfencedCheckpointPredrain` (its `other*` publisher), already pinned to the
  same `publish_committed_chain` serial. A hard-bound commit already published
  beside a checkpoint in this way.
* The drainer never takes the install fence (`drainer_never_fences`). While
  the fence is held, installs wait, so a drain turn finds nothing new to take.
* The long checkpoint phases hold neither the serial nor the fence
  (`long_phases_hold_nothing`), so a requested drain turn is enabled during
  them (`drain_enabled_while_preparing`). In the prior design it was not
  (`mutant_coupled_no_drain_while_preparing`).

## Re-reading the bound after a drain

A commit at the hard bound, or one whose planned frames the pool cannot hold,
publishes the backlog before its WAL append. While the drainer publishes, the
commit waits for the publication serial. The bound counts a taken chain until
its publication ends. So a commit often becomes due because of the drain it
then waits out. Master then published whatever had installed since the drain
took its chain, on the commit's own worker, even when that backlog was nowhere
near the bound. In traced runs these inline publications cost 50 to 240 ms
and set the max.

`publish_committed_chain_unless` now takes `still_due`. Once the commit owns
the serial, and after its stop check, it publishes only if the bound it waited
on still holds (`committed_backlog_due`, or the planned frames still not
fitting). The commit then decides exactly as a commit arriving at that backlog
would (`recheck_is_a_fresh_arrival`), and that is a schedule master already
admits. It skips only below its bound (`recheck_skips_only_below_bound`). It
publishes as master while the bound still holds. A stop still refuses first,
with no effect. It never publishes more than master. Trusting the drain
without the re-read would append at the bound when installs outran the drain
(`mutant_trusting_drain_appends_at_bound`). `backlog_upkeep.qnt` already lets
a contender settle without publishing; only its pin moved.
`a_commit_that_waited_out_a_drain_publishes_only_a_backlog_still_due` is the
court: a commit caught waiting out a paused drain leaves the residual
backlog unpublished, and reopen keeps every acknowledged commit. Measurements
are in `specs/lean/reclaim_writer_hold/README.md` (arm `b`).

## Measured

`worth_sqlite_parity_probe --workload single_row_update --measured 2000`,
`--release`, alternating arm order per attempt, every run recorded. Medians
are over completed attempts; "lower" counts the pairs where the second arm
is lower. The machine also ran other builds, so absolute times are noisy.

`WORTH_PROF` on 73d1ae66f8 (two runs) and 73d1ae66f8 with the drainer (one run):

| | base | drainer |
|---|---|---|
| `WFDUE` (inline hard-bound publications) | 8, 7 | 0 |
| `WFPLAN` (per-commit fallback) | 18, 18 | 19 |
| drain turns during a checkpoint | 0, 0 | 14 of 41 |
| install fence (`execute`) median / max ms | 84 / 206, 73 / 144 | 78 / 180 |

On the base the top 20 commits (130 to 630 ms) are `WFPLAN` fallbacks and
commits waiting while a checkpoint runs. With the drainer `WFDUE` is gone and
the top 20 are `WFPLAN` fallbacks.

Against 73d1ae66f8, 7 completed pairs out of 13 attempts:

| | base | drainer | lower |
|---|---:|---:|---:|
| p50 µs | 7,807 | 7,615 | 6/7 |
| p95 µs | 17,127 | 16,017 | 5/7 |
| p99 µs | 130,715 | 49,887 | 7/7 |
| max µs | 540,655 | 251,342 | 3/7 |
| mean µs | 11,283 | 10,218 | 6/7 |
| full syncs | 3,681 | 3,409 | 4/7 |
| directory syncs | 265 | 210 | 4/7 |
| files created | 1,575 | 1,308 | 4/7 |
| replacements | 234 | 193 | 4/7 |
| footprint MB | 203.5 | 206.2 | 1/7 |
| failed runs | 2/13 | 4/13 | |

The base failures were both `OpenAttemptRetained`. The drainer failures were
`OpenAttemptRetained`, `RelationalDurabilityUnresolved`,
`ServingRequiresInspection` and a query preparation assertion. In the
instrumented failure, a drain turn's frame writes were refused with
`OwedBackgroundTurn` during a checkpoint, publication returned
`FrameWriteback` and serving was revoked. This is the defect #959 fixes.
73d1ae66f8 predates #959, and drains beside checkpoints reach it more often.

On origin/master cff8f5fb2b, which includes #959 (evaluation only, not this
branch's base). The combination arm adds the held `WFPLAN` commit 7c9b2da29f.

| | master | drainer | lower | drainer + `WFPLAN` | lower |
|---|---:|---:|---:|---:|---:|
| completed pairs | | 7 | | 8 | |
| p50 µs | 6,376 | 6,503 | 3/7 | 5,989 | 3/8 |
| p95 µs | 11,820 | 10,380 | 4/7 | 9,887 | 6/8 |
| p99 µs | 58,425 | 44,403 | 7/7 | 33,694 | 8/8 |
| max µs | 314,053 | 209,637 | 4/7 | 222,704 | 6/8 |
| mean µs | 8,653 | 7,739 | 4/7 | 7,266 | 7/8 |
| full syncs | 3,334 | 3,417 | 1/7 | 3,305 | 6/8 |
| directory syncs | 190 | 208 | 1/7 | 181 | 7/8 |
| files created | 1,229 | 1,300 | 1/7 | 1,196 | 6/8 |
| replacements | 172 | 193 | 1/7 | 166 | 6/8 |
| footprint MB | 204.7 | 205.4 | 2/7 | 205.5 | 2/8 |
| failed runs | 0/8 | 1/8 | | 0/8 | |

The master column is the 8-attempt median. The drainer comparison uses the 7
pairs where both arms completed. Its one failure was a clean-close refusal in
the physical close phase, after the close checkpoint. It was not seen in any
other run, including the 8 combination runs that also contain the drainer.

The drainer wins p99 in every pair against both bases. Its p50, max and mean
are not consistent wins, and against 73d1ae66f8 it raises the failure rate
until #959 is present. With `WFPLAN`, p99 and mean win almost every pair, but
p50 wins only 3 of 8. Neither arm meets the bar of consistent wins on p50,
p95, p99, max and mean.

## Run

```
python tools/lean/run_lean.py check specs/lean/decoupled_backlog_drain/DecoupledBacklogDrain.lean
python specs/proof_mirror_check.py
cargo test -p worth-store-application --lib -- readmission
```

## Theorems

| Theorem | Property |
|---|---|
| `inv_init`, `inv_step`, `inv_reachable` | the serial holder is exactly the thread in a publishing phase; only the checkpoint holds the fence, only in its fenced window; the lease is held exactly while the drainer lives; the upkeep exit follows the drainer's |
| `long_phases_hold_nothing` | section preparation and the post-capture phases hold neither the serial nor the fence |
| `drain_enabled_beside_checkpoint`, `drain_enabled_while_preparing` | a requested drain turn is enabled in every upkeep phase that leaves the serial free |
| `vector_drain_beside_prepare`, `vector_coupled_refuses_it` | a concrete schedule drains beside `prepare`; the prior design refuses the same turn |
| `mutant_coupled_no_drain_while_preparing` | the prior design never drains while a checkpoint prepares |
| `drainer_never_fences` | no drainer step takes or releases the install fence |
| `failure_stops_both`, `stop_stops_both` | after a terminal failure or retirement, no cycle and no drain turn starts |
| `retire_no_deadlock`, `retire_rank_decreases` | after retirement some progress step is enabled until both threads exited, and every such step lowers a finite rank |
| `decoupled_bound`, `decoupled_never_inline` | with drain turns of at most `P` ticks, the backlog stays at or below `max S P`, so no commit publishes at the hard bound `H > max S P`, whatever the checkpoint schedule |
| `recheck_is_a_fresh_arrival`, `recheck_skips_only_below_bound`, `recheck_publishes_as_master_when_due`, `stop_refuses_before_recheck`, `recheck_never_publishes_more` | a commit that waited out a drain decides as a fresh arrival at the backlog the drain left, appends only below its bound, refuses on a stop first and never publishes more than master |
| `mutant_master_publishes_what_is_not_due`, `mutant_trusting_drain_appends_at_bound`, `vector_recheck_publishes_outran_backlog` | master republishes a backlog no fresh commit would; skipping without the re-read appends at the bound |
| `coupled_window`, `coupled_window_forces_inline` | in the prior design, a checkpoint that keeps upkeep busy for `H + 1` ticks forces an inline hard-bound publication |
