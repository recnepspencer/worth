/-
Execution-stack placement: when `run_with_execution_stack` runs an owner
operation on the caller's stack, when it pays for a fresh segment, and how much
stack the operation is guaranteed either way.

Mirrors
  crates/worth-execution/src/execution_stack.rs
    `EXECUTION_STACK_RED_ZONE_BYTES` (both `debug_assertions` arms),
    `EXECUTION_STACK_SEGMENT_BYTES`              -> `unoptimized`, `optimized`
    `run_with_execution_stack`                   -> `place`, `available`
  stacker 0.1.25 (registry source, not pinnable here)
    `maybe_grow`: grow unless `remaining_stack() >= red_zone`; an unknown
      remaining grows                            -> `place`
    Windows `guess_os_stack_limit`: the limit sits the thread stack guarantee
      plus two pages above the allocation base. Rust's std sets a 0x5000
      guarantee, so 28 KiB of every stack and segment is never `remaining`
                                                 -> `stackerReserve`

Measured on Windows x86_64 (Ryzen 7 9700X), growth disabled or forced:
  * optimized (`--release`): every interval between two entries fit in the
    1,016,960 bytes a fresh 1 MiB main thread has at entry; `authored_workflow`
    and `observable_workflow` overflow with a 768 KiB red zone   -> `optimizedPeakBound`
  * unoptimized: 3.08 MiB peaks (commit 398a656cd1)              -> `unoptimizedPeak`
-/

-- proof-mirror: crates/worth-execution/src/execution_stack.rs:10-18 sha256:08aea40e5fc8cee8570ecfaeb93973ed181f6766cd17b2c59586d36442dfb7e4
-- proof-mirror: crates/worth-execution/src/execution_stack.rs:23-36 sha256:b790dc5e7615b430ab2caa3fb4615549cf6d76ebe629e769c37fff7d4380ea1c

namespace ExecutionStackBounds

def KiB : Nat := 1024
def MiB : Nat := 1024 * KiB

structure Config where
  redZone : Nat
  segment : Nat

/-- `debug_assertions` builds. -/
def unoptimized : Config := ⟨4 * MiB, 8 * MiB⟩
/-- Builds without `debug_assertions`. -/
def optimized : Config := ⟨1536 * KiB, 8 * MiB⟩

def stackerReserve : Nat := 28 * KiB
def unoptimizedPeak : Nat := 3154 * KiB
def optimizedPeakBound : Nat := MiB

inductive Placement
  | callerStack
  | freshSegment
  deriving DecidableEq, Repr

/-- `stacker::maybe_grow`'s decision. -/
def place (c : Config) : Option Nat → Placement
  | some remaining => if c.redZone ≤ remaining then .callerStack else .freshSegment
  | none => .freshSegment

/-- Operating-system stack segments one entry allocates. -/
def segments : Placement → Nat
  | .callerStack => 0
  | .freshSegment => 1

/-- Stack the operation may use before it overflows. -/
def available (c : Config) (remaining : Option Nat) : Nat :=
  match place c remaining with
  | .callerStack => remaining.getD 0
  | .freshSegment => c.segment - stackerReserve

/-- `remaining_stack()` at an entry `depth` bytes into a fresh thread. -/
def freshThread (reserve depth : Nat) : Option Nat :=
  some (reserve - stackerReserve - depth)

/-- A segment holds the red zone, so the decision is sound. -/
def Sound (c : Config) : Prop := c.redZone + stackerReserve ≤ c.segment

/-! ## Stack safety -/

theorem available_covers_red_zone (c : Config) (hc : Sound c) (remaining : Option Nat) :
    c.redZone ≤ available c remaining := by
  unfold Sound at hc
  cases remaining with
  | none => simp [available, place]; omega
  | some r =>
    unfold available place
    by_cases h : c.redZone ≤ r <;> simp [h] <;> omega

theorem operation_within_red_zone_fits (c : Config) (hc : Sound c) (remaining : Option Nat)
    (peak : Nat) (hp : peak ≤ c.redZone) : peak ≤ available c remaining :=
  Nat.le_trans hp (available_covers_red_zone c hc remaining)

theorem unoptimized_sound : Sound unoptimized := by unfold Sound; decide
theorem optimized_sound : Sound optimized := by unfold Sound; decide

theorem unoptimized_peak_within_red_zone : unoptimizedPeak ≤ unoptimized.redZone := by decide

/-- The optimized red zone is half again the measured optimized bound. -/
theorem optimized_red_zone_margin : 3 * optimizedPeakBound ≤ 2 * optimized.redZone := by decide

theorem optimized_peak_fits_every_entry (remaining : Option Nat) :
    optimizedPeakBound ≤ available optimized remaining :=
  operation_within_red_zone_fits optimized optimized_sound remaining _ (by decide)

/-! ## Placement -/

/-- No segment on a default 2 MiB thread entered within 484 KiB of its base. -/
theorem optimized_two_mib_thread_runs_in_place (depth : Nat) (hd : depth ≤ 484 * KiB) :
    place optimized (freshThread (2 * MiB) depth) = .callerStack ∧
      segments (place optimized (freshThread (2 * MiB) depth)) = 0 := by
  simp only [place, freshThread, optimized, stackerReserve, MiB, KiB] at *
  have h : 1536 * 1024 ≤ 2 * (1024 * 1024) - 28 * 1024 - depth := by omega
  simp [h, segments]

/-- A caller with less than the red zone left always gets a fresh segment. -/
theorem nearly_spent_caller_grows (c : Config) (r : Nat) (hr : r < c.redZone) :
    place c (some r) = .freshSegment ∧ segments (place c (some r)) = 1 := by
  have h : ¬ c.redZone ≤ r := by omega
  simp [place, h, segments]

/-- Entries nested on a grown segment run in place until it is spent to the red zone. -/
theorem nested_entry_stays_on_segment (c : Config) (used : Nat)
    (hu : c.redZone + stackerReserve + used ≤ c.segment) :
    place c (some (c.segment - stackerReserve - used)) = .callerStack := by
  have h : c.redZone ≤ c.segment - stackerReserve - used := by omega
  simp [place, h]

/-! ## Physical limits -/

/-- A fresh 1 MiB thread cannot hold an optimized interval with a 1.5x margin. -/
theorem margin_red_zone_grows_on_one_mib_thread (c : Config)
    (hm : 3 * optimizedPeakBound ≤ 2 * c.redZone) (depth : Nat) :
    place c (freshThread MiB depth) = .freshSegment := by
  simp only [place, freshThread, optimizedPeakBound, stackerReserve, MiB, KiB] at *
  have h : ¬ c.redZone ≤ 1024 * 1024 - 28 * 1024 - depth := by omega
  simp [h]

/-- A threefold margin would grow on every default 2 MiB thread too. -/
theorem threefold_margin_grows_on_two_mib_thread (c : Config)
    (hm : 3 * optimizedPeakBound ≤ c.redZone) (depth : Nat) :
    place c (freshThread (2 * MiB) depth) = .freshSegment := by
  simp only [place, freshThread, optimizedPeakBound, stackerReserve, MiB, KiB] at *
  have h : ¬ c.redZone ≤ 2 * (1024 * 1024) - 28 * 1024 - depth := by omega
  simp [h]

theorem optimized_one_mib_thread_grows (depth : Nat) :
    place optimized (freshThread MiB depth) = .freshSegment :=
  margin_red_zone_grows_on_one_mib_thread optimized optimized_red_zone_margin depth

/-! ## Mutants -/

/-- The previous optimized constants: every default-thread entry paid a segment. -/
theorem mutant_unoptimized_red_zone_grows_on_two_mib_thread (depth : Nat) :
    place unoptimized (freshThread (2 * MiB) depth) = .freshSegment ∧
      segments (place unoptimized (freshThread (2 * MiB) depth)) = 1 := by
  simp only [place, freshThread, unoptimized, stackerReserve, MiB, KiB]
  have h : ¬ 4 * (1024 * 1024) ≤ 2 * (1024 * 1024) - 28 * 1024 - depth := by omega
  simp [h, segments]

/-- A segment smaller than the red zone leaves a grown operation short. -/
theorem mutant_undersized_segment_breaks_safety :
    available ⟨1536 * KiB, MiB⟩ (some 0) < (1536 * KiB) := by decide

/-- Growing only when the red zone remains strands a spent caller. -/
def placeInverted (c : Config) : Option Nat → Placement
  | some remaining => if c.redZone ≤ remaining then .freshSegment else .callerStack
  | none => .freshSegment

theorem mutant_inverted_decision_breaks_safety :
    placeInverted optimized (some 0) = .callerStack ∧ 0 < optimized.redZone := by decide

/-- A red zone that fits the 1 MiB main thread is below the measured bound. -/
theorem mutant_main_thread_red_zone_misses_the_bound :
    ¬ 3 * optimizedPeakBound ≤ 2 * (MiB - stackerReserve) := by decide

end ExecutionStackBounds
