# Store's blocking physical executor

`BlockingStoreExecutor.lean` models the permit gate that admits Store work
to media in place of the embedded Signal readiness thread and the fail-fast
foreground/background dispatch turn.

## The change

Store work used to ask an embedded Signal runtime thread for readiness and
then race for a scheduler turn that refused foreground work outright
(`OwedBackgroundTurn`) whenever background was owed one. A committed WAL
frame could therefore be refused after its commit point by bookkeeping that
no longer recognized it.

Readiness is now a synchronous local grant, and contention is resolved by
waiting in `executor::IoPermitGate`:

- `AdmissibleWork` waits fairly for a permit and may be refused only before
  effects, by cancellation, an expired deadline or shutdown.
- `CommittedSettlement` is minted only once a commit point is crossed. Its
  permit is granted at once whatever the gate's capacity, fairness or
  shutdown state, so settlement of committed work can never be refused.
- Once a background caller has waited behind three consecutive foreground
  grants it is owed the next permit; foreground waits instead of failing.
- Maintenance scopes are counted by the gate: shutdown fences new scopes and
  quiescence means none is open.

## Where production enters it

- Every dispatched Store command (`instance/executor/*`) takes an
  `AdmittedEffect` before any effect, its recovery journal included: a fair
  permit in its dispatch route's lane, then the artifact locks its effect
  footprint names (shared for reads and barriers, exclusive otherwise). It
  releases them as soon as its media call returns.
- A WAL durability barrier that took effect crosses the commit point; the
  `CommittedSettlement` it mints carries the barrier's recovery-record
  retirement under a settlement priority permit.
- Every maintenance pass (repack, evacuation, reclaim and their checkpoints)
  runs in a `MaintenanceScope`, whose every funded step passes the executor's
  safe point.
- Store close and abort begin the executor's shutdown when they stop
  admission, and wait for its quiescence before tearing residency and media
  down. The release that empties the gate wakes that wait; it never polls.

## Run

```
python tools/lean/run_lean.py check specs/lean/blocking_store_executor/BlockingStoreExecutor.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib -- physical_runtime::executor
```

## Theorems

| Theorem | Property |
|---|---|
| `admissible_refusal_is_pre_effect` | refusing admissible work names cancellation, an expired deadline or shutdown |
| `refusal_grants_nothing` | a refusal leaves the gate, and every grant counter, unchanged |
| `settlement_never_refused`, `settlement_ignores_shutdown_and_saturation` | committed settlement is granted in every gate state, including a saturated, shutting-down gate |
| `foreground_turns_bounded` | while a background caller waits with background capacity free, at most three foreground grants pass it |
| `owed_background_is_admitted` | once owed, foreground is not admitted and background is, given a free permit |
| `mutant_unfair_gate_is_caught` | a gate that admits foreground whenever a permit is free lets a fourth grant overtake the waiting background caller |
| `maintenance_count_conserved` | the open maintenance-scope count equals the gate's starting count plus scopes entered minus scopes closed |
| `shutdown_fences_maintenance` | after shutdown, entering maintenance is refused and changes nothing |
| `quiescent_after_every_scope_closes` | a run from no open scope whose scopes all close leaves none open |

## Conformance

`executor::permit_gate::tests` and `executor::artifact_sync_lock::tests`
exercise the mirrored code: the grant order `F F F B F` behind three
foreground grants; refusals only for cancellation, deadline and shutdown;
settlement granted on a saturated, shutting-down gate; eight background and
four foreground threads on a two-permit gate settling every commit while
background progresses; and four readers with two syncers sharing one
artifact's lock for 2,000 operations without a refusal, torn read or
deadlock.

## Outside the model

Waiting is modeled as a caller that is not yet admitted; the condition
variables, wait slices and wake-ups that move a waiter to its next safe point
are not. Work with neither a cancellation token nor a deadline can be refused
only by shutdown, so it waits on the condition variable without a slice until
a release or shutdown wakes it. The artifact lock's reader/writer exclusion is tested, not modeled.
