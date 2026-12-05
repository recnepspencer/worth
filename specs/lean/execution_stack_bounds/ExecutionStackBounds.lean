/-
Execution-stack placement: when `run_with_execution_stack` runs an owner
operation, or `run_with_read_execution_stack` one public read, on the caller's
stack, when it pays for a fresh segment, and how much stack the operation is
guaranteed either way.

Mirrors
  crates/worth-execution/src/execution_stack.rs
    `EXECUTION_STACK_RED_ZONE_BYTES` (both `debug_assertions` arms),
    `EXECUTION_STACK_SEGMENT_BYTES`              -> `unoptimized`, `optimized`
    `READ_EXECUTION_STACK_RED_ZONE_BYTES` (both arms)
                                                 -> `readUnoptimized`, `readOptimized`
    `run_with_execution_stack`, `run_with_read_execution_stack`, `grow_below`
                                                 -> `place`, `available`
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
    and `observable_workflow` overflow with a 768 KiB red zone. Entering every
    interval with exactly N bytes left, the largest owner interval needs
    932 KiB (`observable_workflow` close)                         -> `optimizedPeakBound`
  * optimized reads, the same way at the read entry only: the largest needs
    245 KiB (first read after a cold reopen); a warm point read 151 KiB
                                                                  -> `readPeakBound`
  * unoptimized: 3.08 MiB peaks (commit 398a656cd1)              -> `unoptimizedPeak`
-/

-- proof-mirror: crates/worth-execution/src/execution_stack.rs:14-28 sha256:a72b2875334c4733b2831538aae459e3b6e6c430a80e2de5c4241ebfb630c2a6
-- proof-mirror: crates/worth-execution/src/execution_stack.rs:30-64 sha256:13a040894d82618018a388c8d8f06f9b14e3e65b8ee03a1dd952599e9da53704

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

/-! ## Read tier

`run_with_read_execution_stack` is the same decision with its own red zone.
`debug_assertions` builds keep the owner configuration; optimized builds use a
red zone sized for the measured read interval, small enough for a 1 MiB main
thread. An owner entry a read reaches still decides with the owner red zone. -/

/-- Reads in `debug_assertions` builds: the owner configuration. -/
def readUnoptimized : Config := unoptimized
/-- Reads in builds without `debug_assertions`. -/
def readOptimized : Config := ⟨512 * KiB, 8 * MiB⟩

def readPeakBound : Nat := 256 * KiB

theorem read_unoptimized_is_owner_configuration : readUnoptimized = unoptimized := rfl

theorem read_optimized_sound : Sound readOptimized := by unfold Sound; decide

/-- The optimized read red zone is twice the measured read bound. -/
theorem read_red_zone_margin : 2 * readPeakBound ≤ readOptimized.redZone := by decide

theorem read_peak_fits_every_entry (remaining : Option Nat) :
    readPeakBound ≤ available readOptimized remaining :=
  operation_within_red_zone_fits readOptimized read_optimized_sound remaining _ (by decide)

/-- No segment for an optimized read entered within 484 KiB of a fresh 1 MiB thread's base. -/
theorem read_one_mib_thread_runs_in_place (depth : Nat) (hd : depth ≤ 484 * KiB) :
    place readOptimized (freshThread MiB depth) = .callerStack ∧
      segments (place readOptimized (freshThread MiB depth)) = 0 := by
  simp only [place, freshThread, readOptimized, stackerReserve, MiB, KiB] at *
  have h : 512 * 1024 ≤ 1024 * 1024 - 28 * 1024 - depth := by omega
  simp [h, segments]

/-- An owner entry at the same depth still pays its segment. -/
theorem owner_one_mib_thread_still_grows (depth : Nat) :
    place optimized (freshThread MiB depth) = .freshSegment :=
  optimized_one_mib_thread_grows depth

/-- Growth is monotone: a caller with less stack than one that grows also grows. -/
theorem growth_monotone (c : Config) (r r' : Nat) (hr : r' ≤ r)
    (hg : place c (some r) = .freshSegment) : place c (some r') = .freshSegment := by
  unfold place at *
  by_cases h : c.redZone ≤ r
  · simp [h] at hg
  · have h' : ¬ c.redZone ≤ r' := by omega
    simp [h']

/-- The read tier grows only where the owner tier grows too. -/
theorem read_grows_only_where_owner_grows (remaining : Option Nat)
    (hg : place readOptimized remaining = .freshSegment) :
    place optimized remaining = .freshSegment := by
  cases remaining with
  | none => rfl
  | some r =>
    simp only [place, readOptimized, optimized, KiB] at *
    by_cases h : 512 * 1024 ≤ r
    · simp [h] at hg
    · have h' : ¬ 1536 * 1024 ≤ r := by omega
      simp [h']

/-- A read nested in an in-place read on a 1 MiB thread with too little left still grows. -/
theorem read_nearly_spent_caller_grows (r : Nat) (hr : r < readOptimized.redZone) :
    place readOptimized (some r) = .freshSegment ∧
      segments (place readOptimized (some r)) = 1 :=
  nearly_spent_caller_grows readOptimized r hr

/-! ### Read-tier mutants -/

/-- The read red zone cannot serve owner operations: it is below their measured bound. -/
theorem mutant_read_red_zone_misses_owner_bound :
    readOptimized.redZone < optimizedPeakBound := by decide

/-- Using the owner configuration for reads keeps the 1 MiB main-thread segment. -/
theorem mutant_owner_configuration_for_reads_grows_on_one_mib_thread (depth : Nat) :
    place optimized (freshThread MiB depth) = .freshSegment ∧
      segments (place optimized (freshThread MiB depth)) = 1 := by
  refine ⟨optimized_one_mib_thread_grows depth, ?_⟩
  rw [optimized_one_mib_thread_grows depth]; rfl

end ExecutionStackBounds
