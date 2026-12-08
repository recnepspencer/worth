-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background/backlog_drain.rs:26-47 sha256:2e3ae2a8b27f86c67663dd6df99ff8d2fae1018db9cdcd990764fb9591c8d69b
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background/backlog_drain.rs:64-76 sha256:4f6f127cf3dd0694bd28ee7c4bd3de9bf9634035ba3124b632778e6238bb8db8
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background/backlog_drain.rs:85-99 sha256:c62b39617a2dfff63949a0d49038ba0a7847380437065c0845d6a15e0e132020
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background/backlog_drain.rs:101-148 sha256:ec419a0252a54359963a2cd0127722f3f9952990a5956f435ca58c827853b606
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background.rs:155-161 sha256:42b092952e352336f3ee6267a6819284e35907b2871d1c4e82e6e7cc468fe086
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background.rs:205-233 sha256:30bd6cb4092a5bff36f9543877f762adf93036fb4b895cee45370b3d914ed473
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background.rs:264-292 sha256:7a32279bc933fcd153c9c0de48cbbf4983474ef4e665859b83efbc3f22e79d00
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background.rs:304-325 sha256:426968dfdefb3a39ebb80cf72406a25397591af6f3ae3d2b4524a390f970c723
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background.rs:332-344 sha256:fac4d24dd7e361ae61b8351f4ce850becba9e5fbc8d80286e720c52d6612410c
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/operation/upkeep_source.rs:55-65 sha256:31f811cc95cfc49c537a73384447a236a42599907e41022f8995143ebd0b8869
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/operation.rs:73-80 sha256:2acefabd8e2a31e3b4e651dc8e812b88233aeaa8c816c6b9268db3449bf76e7d
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/worker.rs:112-121 sha256:761f189ed53df0fdb86e27fabcd7db6ef4afab74b1fffb434b006a3b6199e883
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication.rs:47-119 sha256:df0b12ae51e0f97483cea38276ae9d905e3868bbdcaf6138078f2ab19f33f299
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication.rs:61-84 sha256:6b50ee6cd3d8899342650b2d8119b896a39389b2e8146cc555ee3db8ce2bd578
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first.rs:36-60 sha256:32bc0f0018d4b8f45e2eb1d617c20fded73f9dfc9050cee7beed8557e66c38a8
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first.rs:116-127 sha256:59dee2ea2afb824d5b39f03bc380393a691295c4340fc46e01d97ac112a90fa7
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication.rs:312-321 sha256:6bb17000a70dff5e16b0785cdb0b5cbe3cfaca7d243f0b501ed22a8773e76ea3
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/checkpoint/capture.rs:147-172 sha256:a5e0d7063310fe49f2ebec4e7aa81f3c88d497d84af294723ec1d2bfb254cedf
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/checkpoint/capture/execution.rs:27-60 sha256:86dd58dd732032f8e25bb9e8d74728923257d256d03f4ffaafef5143b49ca3cd
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first.rs:140-215 sha256:fd46c0b0479df1b6abb3280467708ff8f333b41eb345a2045d0193a1a495e2f1
/-
A Home's backlog drainer publishes the WAL-first committed backlog on its own
thread, beside the upkeep thread's checkpoint.

Mirrors (worth-store-application `checkpoint/`)
  maintenance/background/backlog_drain.rs
    `UpkeepSignal::request_drain`                 -> `Action.requestDrain`
    `serve` turn (`drain_turn`, `BacklogSource::drain`)
                                                  -> `drainTake`, `drainFinish`, `drainStop`
    `DrainExit::drop`                             -> `drainExit`, `drainStop` (lease first)
  maintenance/background.rs
    `UpkeepSignal::request` / `wake`              -> `requestCycle`
    `serve` cycle (`advance_inline`: backlog, then checkpoint)
                                                  -> `cycleTake`, `cycleDrained`, `cycleStopped`
    `ExitNotice::drop` waits for the drainer      -> `upkeepLeave`, `upkeepExit`
    `UpkeepSignal::stop`, `BackgroundUpkeep::retire` -> `stop`
  operation/upkeep_source.rs `BacklogSource::drain` -> `drainTake` (soft bound only)
  operation.rs `automatic_checkpoint_maintenance`  -> `requestDrain`, `requestCycle`
Mirrors (worth-store `physical_runtime/`)
  committed_publication.rs `publish_committed_chain` (the serial),
    `fence_and_publish_committed_chain`            -> `holder`, `fencedTake`
  checkpoint/capture.rs `admit`, capture/execution.rs `execute` hold the fence
                                                  -> `Up.fencedPublish`, `Up.fenced`
  managed_mutation/wal_first.rs `publish_before_append` at the hard bound
                                                  -> `inlineTake`, `inlineFinish`
  committed_publication.rs `publish_committed_chain_unless` re-reads the bound
    (`still_due`) once it owns the serial          -> `Recheck.prodClaim`

Checkpoint phases on the upkeep thread: the cycle's own backlog publication
(`predrain`, holds the publication serial), section preparation and encoding
(`prepare`, unfenced, the long phase), admission's fenced publication
(`fencedPublish`, fence and serial), capture execution (`fenced`, fence only),
then selection, acknowledgement, completion and reclamation (`finishing`,
unfenced). Every publisher holds the one committed-publication serial; the
safety of any publication beside every checkpoint phase is
`UnfencedCheckpointPredrain` (`other*` actions), which this model reuses as
its publication step and does not re-prove.

  * `inv_reachable`: the serial holder is exactly the thread in a publishing
    phase; only the checkpoint holds the fence, only in its fenced window; the
    drain lease is held exactly while the drainer lives; the upkeep exit is
    published only after the drainer exited (lease released first).
  * `drain_enabled_beside_checkpoint`: a requested drain turn is enabled in
    every upkeep phase that does not hold the serial, the seconds-long
    unfenced `prepare` and `finishing` phases included.
  * `drainer_never_fences`: no drainer step takes or releases the fence.
  * `failure_stops_both`, `stop_stops_both`: a terminal failure or retirement
    starts no further cycle and no further drain turn.
  * `retire_no_deadlock`: after retirement, until both threads exited, some
    thread step is enabled; `retire_rank_decreases` bounds the steps.
  * mutant `coupledVariant` (the drain runs only on the upkeep thread, the
    prior design): `mutant_coupled_no_drain_while_preparing`.
  * quantitative lane (`Backlog`): with drain turns of at most `P` ticks the
    backlog never exceeds `max S P` for every checkpoint schedule, so a
    commit never publishes at the hard bound `H` when `max S P < H`
    (`decoupled_never_inline`); in the coupled design one checkpoint busy for
    `H + 1` ticks forces an inline hard-bound publication
    (`coupled_window_forces_inline`).
  * re-check lane (`Recheck`): a commit that waited out a drain decides as a
    commit arriving at the backlog the drain left would
    (`recheck_is_a_fresh_arrival`), skips only below its bound
    (`recheck_skips_only_below_bound`), publishes as master while the bound
    still holds, refuses on a stop before reading it, and never publishes
    more than master. Mutants: master republishes a backlog that is not due;
    trusting the drain without the re-read appends at the bound.
-/

namespace DecoupledBacklogDrain

inductive Pub
  | drainer
  | cycle
  | checkpoint
  | inline
  deriving DecidableEq, Repr

inductive Up
  | idle
  | predrain
  | prepare
  | fencedPublish
  | fenced
  | finishing
  | leaving
  | exited
  deriving DecidableEq, Repr

inductive Dr
  | idle
  | turn
  | exited
  deriving DecidableEq, Repr

structure St where
  holder : Option Pub
  fence : Bool
  up : Up
  dr : Dr
  drainReq : Bool
  cycleReq : Bool
  stopping : Bool
  failure : Bool
  lease : Bool
  deriving DecidableEq, Repr

def init : St := ⟨none, false, .idle, .idle, false, false, false, false, true⟩

inductive Action
  | requestDrain
  | requestCycle
  | drainTake
  | drainFinish
  | drainStop
  | drainExit
  | cycleTake
  | cycleDrained
  | cycleStopped
  | prepared
  | fencedTake
  | fencedFinish
  | captured
  | finished
  | upkeepLeave
  | upkeepExit
  | inlineTake
  | inlineFinish
  | stop
  deriving DecidableEq, Repr

/-- `decoupled` is production; off, the drain runs only between cycles on the
upkeep thread (the prior design). -/
structure Variant where
  decoupled : Bool

def prod : Variant := ⟨true⟩
def coupledVariant : Variant := ⟨false⟩

/-- The thread may run another turn: `drain_turn` / the upkeep wait loop. -/
def live (s : St) : Bool := !s.stopping && !s.failure

def step (v : Variant) : Action → St → Option St
  | .requestDrain, s => if live s then some { s with drainReq := true } else none
  | .requestCycle, s => if live s then some { s with cycleReq := true } else none
  | .drainTake, s =>
    if s.dr = .idle ∧ s.drainReq ∧ live s ∧ s.up ≠ .leaving ∧ s.holder = none ∧
        (v.decoupled ∨ s.up = .idle) then
      some { s with dr := .turn, drainReq := false, holder := some .drainer }
    else none
  | .drainFinish, s =>
    if s.dr = .turn then some { s with dr := .idle, holder := none } else none
  | .drainStop, s =>
    if s.dr = .turn then
      some { s with dr := .exited, holder := none, lease := false, failure := true }
    else none
  | .drainExit, s =>
    if s.dr = .idle ∧ (!live s ∨ s.up = .leaving) then
      some { s with dr := .exited, lease := false }
    else none
  | .cycleTake, s =>
    if s.up = .idle ∧ s.cycleReq ∧ live s ∧ s.holder = none then
      some { s with up := .predrain, cycleReq := false, holder := some .cycle }
    else none
  | .cycleDrained, s =>
    if s.up = .predrain then some { s with up := .prepare, holder := none } else none
  | .cycleStopped, s =>
    if s.up = .predrain then
      some { s with up := .leaving, holder := none, failure := true }
    else none
  | .prepared, s =>
    if s.up = .prepare then some { s with up := .fencedPublish } else none
  | .fencedTake, s =>
    if s.up = .fencedPublish ∧ s.holder = none ∧ s.fence = false then
      some { s with fence := true, holder := some .checkpoint, up := .fenced }
    else none
  | .fencedFinish, s =>
    if s.up = .fenced ∧ s.holder = some .checkpoint then
      some { s with holder := none }
    else none
  | .captured, s =>
    if s.up = .fenced ∧ s.holder ≠ some .checkpoint then
      some { s with fence := false, up := .finishing }
    else none
  | .finished, s =>
    if s.up = .finishing then some { s with up := .idle } else none
  | .upkeepLeave, s =>
    if s.up = .idle ∧ !live s then some { s with up := .leaving } else none
  | .upkeepExit, s =>
    if s.up = .leaving ∧ s.dr = .exited then some { s with up := .exited } else none
  | .inlineTake, s =>
    if s.holder = none then some { s with holder := some .inline } else none
  | .inlineFinish, s =>
    if s.holder = some .inline then some { s with holder := none } else none
  | .stop, s => some { s with stopping := true }

inductive Reachable (v : Variant) : St → Prop
  | init : Reachable v init
  | step {s s' : St} (a : Action) : Reachable v s → step v a s = some s' → Reachable v s'

/-! ## The production invariant -/

def UpHolds (s : St) : Prop :=
  (s.holder = some .cycle ↔ s.up = .predrain) ∧
  (s.up = .fencedPublish → s.holder ≠ some .checkpoint) ∧
  (s.holder = some .checkpoint → s.up = .fenced)

structure Inv (s : St) : Prop where
  drainerHolds : s.holder = some .drainer ↔ s.dr = .turn
  upHolds : UpHolds s
  fenceWindow : s.fence = true ↔ s.up = .fenced
  leaseLive : s.lease = true ↔ s.dr ≠ .exited
  exitAfterDrainer : s.up = .exited → s.dr = .exited

theorem inv_init : Inv init := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩ <;> simp [init, UpHolds]

theorem inv_step {s s' : St} (a : Action) (h : Inv s) (hs : step prod a s = some s') :
    Inv s' := by
  obtain ⟨hd, ⟨hc, hfp, hck⟩, hf, hl, he⟩ := h
  cases a <;> simp only [step, prod] at hs <;> (try split at hs) <;>
    (try (cases hs)) <;> (try contradiction) <;>
    (first
      | (refine ⟨?_, ⟨?_, ?_, ?_⟩, ?_, ?_, ?_⟩ <;> simp_all <;>
          (try (cases hh : s.holder <;> simp_all)) <;>
          (try (rename_i x; cases x <;> simp_all)))
      | skip)

theorem inv_reachable {s : St} (h : Reachable prod s) : Inv s := by
  induction h with
  | init => exact inv_init
  | step a _ hs ih => exact inv_step a ih hs

/-- The long unfenced checkpoint phases hold neither the serial nor the fence. -/
theorem long_phases_hold_nothing {s : St} (h : Reachable prod s)
    (hp : s.up = .prepare ∨ s.up = .finishing) :
    s.holder ≠ some .cycle ∧ s.holder ≠ some .checkpoint ∧ s.fence = false := by
  obtain ⟨_, ⟨hc, _, hck⟩, hf, _, _⟩ := inv_reachable h
  rcases hp with hp | hp <;> refine ⟨?_, ?_, ?_⟩ <;>
    first | (intro hh; simp_all) | (cases hx : s.fence <;> simp_all)

/-- A requested drain turn is enabled beside every upkeep phase that leaves
the serial free, whatever the upkeep thread is doing. -/
theorem drain_enabled_beside_checkpoint (s : St)
    (hd : s.dr = .idle) (hr : s.drainReq = true) (hl : live s = true)
    (hh : s.holder = none) (hu : s.up ≠ .leaving) :
    (step prod .drainTake s).isSome := by
  simp [step, prod, hd, hr, hl, hh, hu]

/-- In particular while the checkpoint prepares and encodes its sections. -/
theorem drain_enabled_while_preparing (s : St) (hp : s.up = .prepare)
    (hd : s.dr = .idle) (hr : s.drainReq = true) (hl : live s = true)
    (hh : s.holder = none) :
    (step prod .drainTake s).isSome :=
  drain_enabled_beside_checkpoint s hd hr hl hh (by simp [hp])

/-- The prior design: no drain while the upkeep thread runs a checkpoint. -/
theorem mutant_coupled_no_drain_while_preparing (s : St) (hp : s.up = .prepare) :
    step coupledVariant .drainTake s = none := by
  simp [step, coupledVariant, hp]

def run (v : Variant) : List Action → St → Option St
  | [], s => some s
  | a :: rest, s => (step v a s).bind (run v rest)

/-- A concrete schedule: upkeep enters `prepare`, a commit requests a drain,
and the drainer takes its turn and finishes beside the checkpoint. -/
theorem vector_drain_beside_prepare :
    (run prod [.requestCycle, .cycleTake, .cycleDrained, .requestDrain, .drainTake,
      .drainFinish] init).map (fun s => (s.up, s.dr, s.holder)) =
      some (.prepare, .idle, none) := by decide

theorem vector_coupled_refuses_it :
    run coupledVariant [.requestCycle, .cycleTake, .cycleDrained, .requestDrain,
      .drainTake] init = none := by decide

def drainerAction : Action → Bool
  | .requestDrain | .drainTake | .drainFinish | .drainStop | .drainExit => true
  | _ => false

/-- No drainer step takes or releases the install fence. -/
theorem drainer_never_fences {s s' : St} (a : Action) (ha : drainerAction a = true)
    (hs : step prod a s = some s') : s'.fence = s.fence := by
  cases a <;> simp [drainerAction] at ha <;> simp only [step] at hs <;>
    (try split at hs) <;> (try cases hs) <;> first | rfl | contradiction

theorem failure_stops_both (v : Variant) (s : St) (hf : s.failure = true) :
    step v .cycleTake s = none ∧ step v .drainTake s = none := by
  simp [step, live, hf]

theorem stop_stops_both (v : Variant) (s : St) (hs : s.stopping = true) :
    step v .cycleTake s = none ∧ step v .drainTake s = none := by
  simp [step, live, hs]

/-- Retirement and failure progress: thread steps and a commit leaving the serial. -/
def progressAction : Action → Bool
  | .requestDrain | .requestCycle | .inlineTake | .stop => false
  | _ => true

/-- After retirement, until both threads exited, some progress step is enabled. -/
theorem retire_no_deadlock {s : St} (h : Reachable prod s) (hs : s.stopping = true)
    (hn : ¬(s.up = .exited ∧ s.dr = .exited)) :
    ∃ a, progressAction a = true ∧ (step prod a s).isSome := by
  obtain ⟨hd, ⟨hc, _, hck⟩, hf, _, _⟩ := inv_reachable h
  cases hdr : s.dr with
  | idle => exact ⟨.drainExit, rfl, by simp [step, live, hdr, hs]⟩
  | turn => exact ⟨.drainFinish, rfl, by simp [step, hdr]⟩
  | exited =>
    cases hup : s.up with
    | idle => exact ⟨.upkeepLeave, rfl, by simp [step, live, hup, hs]⟩
    | predrain => exact ⟨.cycleDrained, rfl, by simp [step, hup]⟩
    | prepare => exact ⟨.prepared, rfl, by simp [step, hup]⟩
    | fencedPublish =>
      have hfe : s.fence = false := by
        cases hx : s.fence <;> simp_all
      cases hh : s.holder with
      | none => exact ⟨.fencedTake, rfl, by simp [step, hup, hh, hfe]⟩
      | some p =>
        cases p with
        | drainer => simp_all
        | cycle => simp_all
        | checkpoint => simp_all
        | inline => exact ⟨.inlineFinish, rfl, by simp [step, hh]⟩
    | fenced =>
      by_cases hh : s.holder = some .checkpoint
      · exact ⟨.fencedFinish, rfl, by simp [step, hup, hh]⟩
      · exact ⟨.captured, rfl, by simp [step, hup, hh]⟩
    | finishing => exact ⟨.finished, rfl, by simp [step, hup]⟩
    | leaving => exact ⟨.upkeepExit, rfl, by simp [step, hup, hdr]⟩
    | exited => exact absurd ⟨hup, hdr⟩ hn

def drRank : Dr → Nat
  | .turn => 2
  | .idle => 1
  | .exited => 0

def upRank : Up → Nat
  | .predrain => 8
  | .prepare => 7
  | .fencedPublish => 6
  | .fenced => 4
  | .finishing => 3
  | .idle => 2
  | .leaving => 1
  | .exited => 0

def holderRank : Option Pub → Nat
  | some .checkpoint => 1
  | some .inline => 1
  | _ => 0

def rank (s : St) : Nat := drRank s.dr + upRank s.up + holderRank s.holder

/-- Every progress step after retirement strictly lowers the rank, so
retirement completes in at most `rank` progress steps. -/
theorem retire_rank_decreases {s s' : St} (a : Action) (hs : s.stopping = true)
    (hp : progressAction a = true) (h : step prod a s = some s') : rank s' < rank s := by
  cases a <;> simp [progressAction] at hp <;> simp only [step, live, hs] at h <;>
    (try split at h) <;> (try cases h) <;> (try contradiction) <;>
    (simp_all [rank, drRank, upRank, holderRank] <;> omega)

namespace Backlog

/-- One tick: a commit arrives, publishing the backlog inline first when it
is at the hard bound `H`; a drain turn in flight counts down; an idle
drainer allowed to run takes a backlog at the soft bound `S` for `P` ticks. -/
structure B where
  backlog : Nat
  timer : Nat
  inline : Nat
  deriving DecidableEq, Repr

def tick (S P H : Nat) (canDrain : Bool) (b : B) : B :=
  let bk := if H ≤ b.backlog then 1 else b.backlog + 1
  let inl := if H ≤ b.backlog then b.inline + 1 else b.inline
  if 0 < b.timer then ⟨bk, b.timer - 1, inl⟩
  else if canDrain ∧ S ≤ bk then ⟨0, P, inl⟩
  else ⟨bk, 0, inl⟩

def sim (S P H : Nat) (canDrain : Nat → Bool) : Nat → B
  | 0 => ⟨0, 0, 0⟩
  | n + 1 => tick S P H (canDrain n) (sim S P H canDrain n)

/-- Whether a drain turn may start at tick `t` while upkeep is `busy t`. -/
def drainAllowed (v : Variant) (busy : Nat → Bool) (t : Nat) : Bool :=
  v.decoupled || !busy t

theorem decoupled_bound (S P H : Nat) (hM : max S P < H) (busy : Nat → Bool) (n : Nat) :
    let b := sim S P H (drainAllowed prod busy) n
    b.backlog + b.timer ≤ max S P ∧ b.inline = 0 := by
  induction n with
  | zero => simp [sim]
  | succ n ih =>
    simp only [sim]
    generalize sim S P H (drainAllowed prod busy) n = b at ih ⊢
    obtain ⟨hb, hi⟩ := ih
    have hnh : ¬ H ≤ b.backlog := by omega
    simp only [tick, hnh, ite_false, drainAllowed, prod]
    by_cases ht : 0 < b.timer
    · simp [ht]; omega
    · by_cases hs : S ≤ b.backlog + 1
      · simp [ht, hs, hi]; omega
      · simp [ht, hs, hi]; omega

/-- With drain turns of at most `P` ticks, no commit publishes at the hard
bound, for every checkpoint schedule. -/
theorem decoupled_never_inline (S P H : Nat) (hM : max S P < H) (busy : Nat → Bool)
    (n : Nat) : (sim S P H (drainAllowed prod busy) n).inline = 0 :=
  (decoupled_bound S P H hM busy n).2

theorem tick_inline_mono (S P H : Nat) (c : Bool) (b : B) :
    b.inline ≤ (tick S P H c b).inline := by
  unfold tick
  by_cases hh : H ≤ b.backlog <;> by_cases ht : 0 < b.timer <;> simp [hh, ht] <;>
    split <;> simp

theorem tick_blocked (S P H : Nat) (b : B) :
    (tick S P H false b).inline = b.inline + 1 ∨
      ((tick S P H false b).inline = b.inline ∧
        (tick S P H false b).backlog = b.backlog + 1) := by
  unfold tick
  by_cases hh : H ≤ b.backlog <;> by_cases ht : 0 < b.timer <;> simp [hh, ht]

theorem coupled_window (S P H : Nat) (busy : Nat → Bool) (t0 : Nat) :
    ∀ k, (∀ t, t0 ≤ t → t < t0 + k → busy t = true) →
      (sim S P H (drainAllowed coupledVariant busy) t0).inline <
          (sim S P H (drainAllowed coupledVariant busy) (t0 + k)).inline ∨
        ((sim S P H (drainAllowed coupledVariant busy) (t0 + k)).inline =
            (sim S P H (drainAllowed coupledVariant busy) t0).inline ∧
          (sim S P H (drainAllowed coupledVariant busy) (t0 + k)).backlog =
            (sim S P H (drainAllowed coupledVariant busy) t0).backlog + k) := by
  intro k
  induction k with
  | zero => intro _; right; simp
  | succ k ih =>
    intro hw
    have hk := ih (fun t h1 h2 => hw t h1 (by omega))
    have hb : busy (t0 + k) = true := hw (t0 + k) (by omega) (by omega)
    have hblocked : drainAllowed coupledVariant busy (t0 + k) = false := by
      simp [drainAllowed, coupledVariant, hb]
    rw [show t0 + (k + 1) = (t0 + k) + 1 by omega]
    simp only [sim, hblocked]
    rcases tick_blocked S P H (sim S P H (drainAllowed coupledVariant busy) (t0 + k)) with
      h | ⟨h1, h2⟩
    · left; rw [h]; omega
    · rw [h1, h2]; omega

/-- The prior design: one checkpoint keeping upkeep busy for `H + 1` ticks
forces a commit to publish the backlog inline at the hard bound. -/
theorem coupled_window_forces_inline (S P H : Nat) (busy : Nat → Bool) (t0 : Nat)
    (hw : ∀ t, t0 ≤ t → t < t0 + (H + 1) → busy t = true) :
    (sim S P H (drainAllowed coupledVariant busy) t0).inline <
      (sim S P H (drainAllowed coupledVariant busy) (t0 + (H + 1))).inline := by
  rcases coupled_window S P H busy t0 H (fun t h1 h2 => hw t h1 (by omega)) with h | ⟨h1, h2⟩
  · have hb : busy (t0 + H) = true := hw (t0 + H) (by omega) (by omega)
    have hm := tick_inline_mono S P H (drainAllowed coupledVariant busy (t0 + H))
      (sim S P H (drainAllowed coupledVariant busy) (t0 + H))
    rw [show t0 + (H + 1) = (t0 + H) + 1 by omega]
    simp only [sim]
    omega
  · have hb : busy (t0 + H) = true := hw (t0 + H) (by omega) (by omega)
    have hblocked : drainAllowed coupledVariant busy (t0 + H) = false := by
      simp [drainAllowed, coupledVariant, hb]
    rw [show t0 + (H + 1) = (t0 + H) + 1 by omega]
    simp only [sim, hblocked]
    generalize hs : sim S P H (drainAllowed coupledVariant busy) (t0 + H) = b at h1 h2
    have hh : H ≤ b.backlog := by omega
    unfold tick
    by_cases ht : 0 < b.timer <;> simp [hh, ht] <;> omega

end Backlog

/-! ## Re-reading the bound after a drain

A commit at the hard bound (or whose planned frames the pool cannot hold)
publishes the backlog before its WAL append. While the drainer holds the
publication serial the commit waits; the drain it waits out publishes every
delta installed before that drain's take. Once the commit owns the serial,
`publish_committed_chain_unless` re-reads the bound (`still_due`) and
publishes only what is still due. What the commit then finds is the
`residual`: deltas installed after the drain's take. Installs that race the
commit's own append are the same for every variant, so they are left out. -/

namespace Recheck

/-- What a commit finds once it owns the serial: the residual backlog, the
bound it waited on (`committed_backlog_due`, or the planned frames not
fitting), and whether its cancellation or deadline stopped it. -/
structure Claim where
  residual : Nat
  due : Nat → Bool
  stopped : Bool

inductive Result
  | refused
  | published (bytes : Nat)
  | skipped
  deriving DecidableEq, Repr

/-- Production: stops first, then the re-read bound. -/
def prodClaim (c : Claim) : Result :=
  if c.stopped then .refused
  else if c.due c.residual then .published c.residual
  else .skipped

/-- Master: the bound read before the wait decides; whatever the drain left
is published. -/
def masterClaim (c : Claim) : Result :=
  if c.stopped then .refused else .published c.residual

/-- The backlog the commit's WAL append runs beside. -/
def backlogAtAppend (c : Claim) : Result → Nat
  | .published _ => 0
  | _ => c.residual

/-- A commit that arrives at this backlog without waiting: it publishes only
when the bound is reached. -/
def fresh (due : Nat → Bool) (backlog : Nat) : Result :=
  if due backlog then .published backlog else .skipped

/-- After waiting out a drain, the commit decides as a commit arriving at
the residual backlog would, which is already an admitted schedule. -/
theorem recheck_is_a_fresh_arrival (c : Claim) (h : c.stopped = false) :
    prodClaim c = fresh c.due c.residual := by
  simp [prodClaim, fresh, h]

/-- A commit that skips the publication appends only below its bound. -/
theorem recheck_skips_only_below_bound (c : Claim) (h : prodClaim c = .skipped) :
    c.due (backlogAtAppend c (prodClaim c)) = false := by
  rw [h]
  unfold prodClaim at h
  by_cases hs : c.stopped <;> by_cases hd : c.due c.residual <;> simp_all [backlogAtAppend]

/-- While the bound still holds the commit publishes as master did. -/
theorem recheck_publishes_as_master_when_due (c : Claim) (h : c.due c.residual = true) :
    prodClaim c = masterClaim c := by
  simp [prodClaim, masterClaim, h]

/-- A stop refuses before the bound is read, with no effect, as on master. -/
theorem stop_refuses_before_recheck (c : Claim) (h : c.stopped = true) :
    prodClaim c = .refused ∧ masterClaim c = .refused := by
  simp [prodClaim, masterClaim, h]

def publishedBytes : Result → Nat
  | .published bytes => bytes
  | _ => 0

/-- The re-check never publishes more than master. -/
theorem recheck_never_publishes_more (c : Claim) :
    publishedBytes (prodClaim c) ≤ publishedBytes (masterClaim c) := by
  unfold prodClaim masterClaim
  by_cases hs : c.stopped <;> by_cases hd : c.due c.residual <;> simp [hs, hd, publishedBytes]

/-- Hard bound 10, a residual of 3 bytes the drain left. -/
def drained : Claim := ⟨3, fun backlog => decide (10 ≤ backlog), false⟩

/-- Master publishes a backlog no commit arriving fresh would publish. -/
theorem mutant_master_publishes_what_is_not_due :
    masterClaim drained = .published 3 ∧ fresh drained.due drained.residual = .skipped := by
  decide

/-- Trusting the drain without re-reading the bound appends at the bound
when installs outran the drain. -/
def trustingClaim (c : Claim) : Result := if c.stopped then .refused else .skipped

def outran : Claim := ⟨12, fun backlog => decide (10 ≤ backlog), false⟩

theorem mutant_trusting_drain_appends_at_bound :
    outran.due (backlogAtAppend outran (trustingClaim outran)) = true := by decide

theorem vector_recheck_publishes_outran_backlog :
    prodClaim outran = .published 12 ∧ prodClaim drained = .skipped := by decide

end Recheck

end DecoupledBacklogDrain
