import SealedWalModel

/- Assumptions & Code-Path Map
System guarantee: a crash while a chunked record is in flight recovers a
prefix of the log as it stood before the record's Begin, never the record
itself (`crash_in_flight_recovers_pre_begin_prefix`); when that prefix was
durable, recovery returns exactly it (`durable_pre_begin_prefix_recovered`).

Assumptions, stated as hypotheses of the theorems:
  D1 The crash keeps at least the synced prefix and no frame past the log
     (`keeps : t.synced ≤ k`, `within : k ≤ t.log.length`): the media
     assumption A3 of SealedWalReceipt.lean, as `Step.crash` takes it.
  D2 The prefix before Begin was durable (`durable : s.synced = s.log.length`):
     a completed full sync covered every frame before the Begin, as a
     `StrictFullSync` commit or `make_durable` before the chunked commit
     leaves it (crates/worth-store/src/wal/group_commit.rs `drive`).
  D3 From the Begin to the crash no End lands (`InFlight`): every step keeps
     the record pending; `chunk_step` in
     crates/worth-store/src/kernel/chunk_reassembly.rs completes a record
     only on its End, and crates/worth-store/src/wal/frame/decode.rs
     `read_record` serves nothing before it.

Modeled Rust paths: crates/worth-store/src/recovery/mod.rs (`reserve`, then
`repair_tail` cutting the unfinished sequence), crates/worth-store/src/recovery/scan.rs.

Rust witnesses:
  crates/worth-store/tests/suite/chunked_wal/crashes.rs::a_process_exit_at_any_chunk_append_recovers_exactly_the_prior_records
  crates/worth-store/tests/suite/chunked_wal/crashes.rs::power_loss_inside_a_chunked_record_keeps_every_earlier_record
-/

namespace SealedWalReceipt

/-- The steps from the state before a chunked record's Begin to a crash: the
Begin, then any steps (middle chunks, syncs, receipts for earlier frames)
that keep the record in flight. No End lands. -/
inductive InFlight (s : State) : State → Prop where
  | begin {t : State} : s.pending = none → Step s t → t.pending ≠ none → InFlight s t
  | step {t u : State} : InFlight s t → Step t u → u.pending ≠ none → InFlight s u

/-- A crash keeping `k` frames, then recovery: settle the prefix, reserve
the next epoch with the cut, serve. -/
def crashRecover (t : State) (k : Nat) : State :=
  let down := { t with phase := .down, log := t.log.take k, pending := none }
  let settled := { down with synced := down.log.length }
  let reserved := { settled with manifest := settled.manifest + 1, cut := settled.log.length,
                                 phase := .reserved }
  { reserved with phase := .serving reserved.manifest }

/-- A step that leaves a record in flight writes no record: the log is
unchanged and the synced prefix only grows. -/
theorem live_step_keeps_log {t u : State} (reach : Reachable t) (step : Step t u)
    (live : u.pending ≠ none) : u.log = t.log ∧ t.synced ≤ u.synced ∧ Reachable u := by
  have next := Reachable.step reach step
  have le := (reachable_inv reach).synced_le
  cases step with
  | append _ idle => exact absurd idle live
  | appendBegin => exact ⟨rfl, Nat.le_refl _, next⟩
  | appendCont => exact ⟨rfl, Nat.le_refl _, next⟩
  | appendEnd => exact absurd rfl live
  | sync => exact ⟨rfl, le, next⟩
  | mint => exact ⟨rfl, Nat.le_refl _, next⟩
  | crash => exact absurd rfl live
  | settle => exact ⟨rfl, le, next⟩
  | deferRead => exact ⟨rfl, Nat.le_refl _, next⟩
  | reserve => exact ⟨rfl, Nat.le_refl _, next⟩
  | serve => exact ⟨rfl, Nat.le_refl _, next⟩

theorem inFlight_keeps_log {s t : State} (reach : Reachable s) (flight : InFlight s t) :
    t.log = s.log ∧ s.synced ≤ t.synced ∧ Reachable t := by
  induction flight with
  | begin _ step live => exact live_step_keeps_log reach step live
  | step _ step live ih =>
    obtain ⟨log, synced, here⟩ := ih
    obtain ⟨log', synced', next⟩ := live_step_keeps_log here step live
    exact ⟨log'.trans log, Nat.le_trans synced synced', next⟩

/-- Under D1 and D3, recovery after a crash inside a chunk sequence serves
the log as it stood before the Begin, cut to what the crash kept: at least
its synced prefix, never past it, so never the record in flight. -/
theorem crash_in_flight_recovers_pre_begin_prefix {s t : State} {k : Nat}
    (reach : Reachable s) (flight : InFlight s t)
    (keeps : t.synced ≤ k) (within : k ≤ t.log.length) :
    Reachable (crashRecover t k) ∧ (crashRecover t k).log = s.log.take k ∧
      s.synced ≤ k ∧ k ≤ s.log.length ∧ (crashRecover t k).pending = none := by
  obtain ⟨log, synced, here⟩ := inFlight_keeps_log reach flight
  have crashed := Reachable.step here (Step.crash keeps within)
  have settled := Reachable.step crashed (Step.settle (by simp))
  have reserved := Reachable.step settled (Step.reserve (by simp) (by simp))
  have served := Reachable.step reserved (Step.serve (by simp))
  refine ⟨by simpa [crashRecover] using served, by simp [crashRecover, log], by omega,
    by rw [← log]; exact within, by simp [crashRecover]⟩

/-- Under D1, D2 and D3, recovery returns exactly the durable log from
before the Begin. -/
theorem durable_pre_begin_prefix_recovered {s t : State} {k : Nat}
    (reach : Reachable s) (flight : InFlight s t)
    (durable : s.synced = s.log.length)
    (keeps : t.synced ≤ k) (within : k ≤ t.log.length) :
    (crashRecover t k).log = s.log := by
  obtain ⟨_, log, low, high, _⟩ := crash_in_flight_recovers_pre_begin_prefix reach flight keeps within
  rw [log, show k = s.log.length by omega, List.take_length]

end SealedWalReceipt
