-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/admission/budget.rs:15-15 sha256:8c476ced82555a2e5d39dd7b5958323c8d1bd48071e62da65772fd771d88ed67
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/admission/budget.rs:32-39 sha256:ece2db0bb50be8874909e35810ffcafb31fc14ca436a6ee082bbc46c87471478
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/admission/budget.rs:108-163 sha256:46cba15de5a7815fe1b0a14c8f502f00a2ca1bffeebf7f8cfe8803180986200c
/-
Coupled Store storage budget (`StorageBudgetEnvelope`, issue #1008).

Mirrors
  workspaces/worth-store/crates/worth-store/src/physical_runtime/admission/budget.rs
    `MIN_STORAGE_CHUNK_BYTES`              -> `minChunk`
    `StorageBudgetConfig::DEFAULT`         -> `defaultConfig`
    `StorageBudgetEnvelope::validate`      -> `validate`
    `BudgetEnvelopeDenial`                 -> `Denial`

Rust declares every field as `u64` and forms the two compound bounds
(`trigger + segment`, `4 * chunk`) in `u128`, so for `u64` inputs every Rust
comparison is the exact natural-number comparison modelled here; `/ 2` is
floor division in both. `validate` checks the inequalities in a fixed order
and refuses with the first one violated.

  * `validate_sound`, `validate_complete`, `accepted_iff_coupled`: `validate`
    accepts exactly the configurations satisfying the four coupled
    inequalities, and an accepted envelope is the declared configuration;
  * `accepted_positive`, `accepted_chunk_lt_segment`,
    `accepted_trigger_lt_hard`, `accepted_working_set_le_hard`: every
    accepted envelope is strictly positive, its chunk is smaller than a
    segment, its checkpoint trigger is below the hard backpressure bound and
    its frame-cache working set fits under that bound;
  * `accepted_no_overflow`: for `u64` inputs neither compound bound of an
    accepted envelope leaves `u64`;
  * `denied_*_iff`: each denial is returned exactly when its inequality is
    the first one violated (mutant-sensitive: swapping, dropping or weakening
    any check breaks one of these);
  * `rejects_*`: violating any single inequality is refused;
  * `default_accepted`, `tight_accepted`, `vector_*`: the decided vectors the
    Rust unit tests in `admission/budget/tests.rs` replay.
-/

namespace StoreBudgetEnvelope

/-- Smallest chunk the envelope admits (64 KiB). -/
abbrev minChunk : Nat := 65536

/-- One past the largest `u64`. -/
abbrev u64Bound : Nat := 18446744073709551616

structure Config where
  walSegment : Nat
  walAppendLimit : Nat
  maxChunk : Nat
  checkpointTrigger : Nat
  hardBackpressure : Nat
  frameCache : Nat
  deriving DecidableEq, Repr

inductive Denial where
  | chunkBelowMinimum
  | chunkExceedsAppendLimit
  | appendLimitExceedsHalfSegment
  | checkpointTriggerBelowSegment
  | backpressureBelowTriggerPlusSegment
  | frameCacheBelowWorkingSet
  deriving DecidableEq, Repr

inductive Verdict where
  | accepted (envelope : Config)
  | denied (denial : Denial)
  deriving DecidableEq, Repr

/-- `StorageBudgetEnvelope::validate`, check for check. -/
def validate (c : Config) : Verdict :=
  if c.maxChunk < minChunk then .denied .chunkBelowMinimum
  else if c.walAppendLimit < c.maxChunk then .denied .chunkExceedsAppendLimit
  else if c.walSegment / 2 < c.walAppendLimit then .denied .appendLimitExceedsHalfSegment
  else if c.checkpointTrigger < c.walSegment then .denied .checkpointTriggerBelowSegment
  else if c.hardBackpressure < c.checkpointTrigger + c.walSegment then
    .denied .backpressureBelowTriggerPlusSegment
  else if c.frameCache < 4 * c.maxChunk then .denied .frameCacheBelowWorkingSet
  else .accepted c

/-- The four coupled inequalities of the specification (the first split into
its three links). -/
structure Coupled (c : Config) : Prop where
  chunk_min : minChunk ≤ c.maxChunk
  chunk_le_append : c.maxChunk ≤ c.walAppendLimit
  append_le_half : c.walAppendLimit ≤ c.walSegment / 2
  segment_le_trigger : c.walSegment ≤ c.checkpointTrigger
  trigger_segment_le_hard : c.checkpointTrigger + c.walSegment ≤ c.hardBackpressure
  working_set_le_cache : 4 * c.maxChunk ≤ c.frameCache

/-- Every declared field is a `u64`. -/
def Fits (c : Config) : Prop :=
  c.walSegment < u64Bound ∧ c.walAppendLimit < u64Bound ∧ c.maxChunk < u64Bound ∧
    c.checkpointTrigger < u64Bound ∧ c.hardBackpressure < u64Bound ∧ c.frameCache < u64Bound

/-! ## Soundness and completeness -/

theorem validate_sound {c e : Config} (h : validate c = .accepted e) :
    e = c ∧ Coupled c := by
  unfold validate at h
  by_cases h1 : c.maxChunk < minChunk
  · simp [h1] at h
  by_cases h2 : c.walAppendLimit < c.maxChunk
  · simp [h1, h2] at h
  by_cases h3 : c.walSegment / 2 < c.walAppendLimit
  · simp [h1, h2, h3] at h
  by_cases h4 : c.checkpointTrigger < c.walSegment
  · simp [h1, h2, h3, h4] at h
  by_cases h5 : c.hardBackpressure < c.checkpointTrigger + c.walSegment
  · simp [h1, h2, h3, h4, h5] at h
  by_cases h6 : c.frameCache < 4 * c.maxChunk
  · simp [h1, h2, h3, h4, h5, h6] at h
  simp [h1, h2, h3, h4, h5, h6] at h
  exact ⟨h.symm, ⟨by omega, by omega, by omega, by omega, by omega, by omega⟩⟩

theorem validate_complete {c : Config} (h : Coupled c) : validate c = .accepted c := by
  have h1 : ¬ c.maxChunk < minChunk := by have := h.chunk_min; omega
  have h2 : ¬ c.walAppendLimit < c.maxChunk := by have := h.chunk_le_append; omega
  have h3 : ¬ c.walSegment / 2 < c.walAppendLimit := by have := h.append_le_half; omega
  have h4 : ¬ c.checkpointTrigger < c.walSegment := by have := h.segment_le_trigger; omega
  have h5 : ¬ c.hardBackpressure < c.checkpointTrigger + c.walSegment := by
    have := h.trigger_segment_le_hard; omega
  have h6 : ¬ c.frameCache < 4 * c.maxChunk := by have := h.working_set_le_cache; omega
  simp [validate, h1, h2, h3, h4, h5, h6]

theorem accepted_iff_coupled (c : Config) :
    (∃ e, validate c = .accepted e) ↔ Coupled c :=
  ⟨fun ⟨_, h⟩ => (validate_sound h).2, fun h => ⟨c, validate_complete h⟩⟩

/-! ## Consequences carried by every accepted envelope -/

theorem accepted_positive {c e : Config} (h : validate c = .accepted e) :
    0 < e.maxChunk ∧ 0 < e.walAppendLimit ∧ 0 < e.walSegment ∧ 0 < e.checkpointTrigger ∧
      0 < e.hardBackpressure ∧ 0 < e.frameCache := by
  obtain ⟨rfl, k⟩ := validate_sound h
  have := k.chunk_min; have := k.chunk_le_append; have := k.append_le_half
  have : minChunk = 65536 := rfl
  have := k.segment_le_trigger; have := k.trigger_segment_le_hard
  have := k.working_set_le_cache
  omega

theorem accepted_chunk_lt_segment {c e : Config} (h : validate c = .accepted e) :
    e.maxChunk < e.walSegment := by
  obtain ⟨rfl, k⟩ := validate_sound h
  have := k.chunk_min; have := k.chunk_le_append; have := k.append_le_half
  have : minChunk = 65536 := rfl
  omega

theorem accepted_trigger_lt_hard {c e : Config} (h : validate c = .accepted e) :
    e.checkpointTrigger < e.hardBackpressure := by
  obtain ⟨rfl, k⟩ := validate_sound h
  have := k.chunk_min; have := k.chunk_le_append; have := k.append_le_half
  have : minChunk = 65536 := rfl
  have := k.trigger_segment_le_hard
  omega

theorem accepted_working_set_le_hard {c e : Config} (h : validate c = .accepted e) :
    4 * e.maxChunk ≤ e.hardBackpressure := by
  obtain ⟨rfl, k⟩ := validate_sound h
  have := k.chunk_le_append; have := k.append_le_half
  have := k.segment_le_trigger; have := k.trigger_segment_le_hard
  omega

theorem accepted_no_overflow {c e : Config} (fits : Fits c) (h : validate c = .accepted e) :
    e.checkpointTrigger + e.walSegment < u64Bound ∧ 4 * e.maxChunk < u64Bound := by
  have hw := accepted_working_set_le_hard h
  obtain ⟨rfl, k⟩ := validate_sound h
  have := k.trigger_segment_le_hard
  obtain ⟨_, _, _, _, hard, _⟩ := fits
  omega

/-! ## Each denial is exactly the first violated inequality -/

theorem denied_chunk_below_minimum_iff (c : Config) :
    validate c = .denied .chunkBelowMinimum ↔ c.maxChunk < minChunk := by
  unfold validate
  by_cases h1 : c.maxChunk < minChunk <;>
  by_cases h2 : c.walAppendLimit < c.maxChunk <;>
  by_cases h3 : c.walSegment / 2 < c.walAppendLimit <;>
  by_cases h4 : c.checkpointTrigger < c.walSegment <;>
  by_cases h5 : c.hardBackpressure < c.checkpointTrigger + c.walSegment <;>
  by_cases h6 : c.frameCache < 4 * c.maxChunk <;>
  simp [h1, h2, h3, h4, h5, h6] <;> omega

theorem denied_chunk_exceeds_append_limit_iff (c : Config) :
    validate c = .denied .chunkExceedsAppendLimit ↔
      minChunk ≤ c.maxChunk ∧ c.walAppendLimit < c.maxChunk := by
  unfold validate
  by_cases h1 : c.maxChunk < minChunk <;>
  by_cases h2 : c.walAppendLimit < c.maxChunk <;>
  by_cases h3 : c.walSegment / 2 < c.walAppendLimit <;>
  by_cases h4 : c.checkpointTrigger < c.walSegment <;>
  by_cases h5 : c.hardBackpressure < c.checkpointTrigger + c.walSegment <;>
  by_cases h6 : c.frameCache < 4 * c.maxChunk <;>
  simp [h1, h2, h3, h4, h5, h6] <;> omega

theorem denied_append_limit_exceeds_half_segment_iff (c : Config) :
    validate c = .denied .appendLimitExceedsHalfSegment ↔
      minChunk ≤ c.maxChunk ∧ c.maxChunk ≤ c.walAppendLimit ∧
        c.walSegment / 2 < c.walAppendLimit := by
  unfold validate
  by_cases h1 : c.maxChunk < minChunk <;>
  by_cases h2 : c.walAppendLimit < c.maxChunk <;>
  by_cases h3 : c.walSegment / 2 < c.walAppendLimit <;>
  by_cases h4 : c.checkpointTrigger < c.walSegment <;>
  by_cases h5 : c.hardBackpressure < c.checkpointTrigger + c.walSegment <;>
  by_cases h6 : c.frameCache < 4 * c.maxChunk <;>
  simp [h1, h2, h3, h4, h5, h6] <;> omega

theorem denied_checkpoint_trigger_below_segment_iff (c : Config) :
    validate c = .denied .checkpointTriggerBelowSegment ↔
      minChunk ≤ c.maxChunk ∧ c.maxChunk ≤ c.walAppendLimit ∧
        c.walAppendLimit ≤ c.walSegment / 2 ∧ c.checkpointTrigger < c.walSegment := by
  unfold validate
  by_cases h1 : c.maxChunk < minChunk <;>
  by_cases h2 : c.walAppendLimit < c.maxChunk <;>
  by_cases h3 : c.walSegment / 2 < c.walAppendLimit <;>
  by_cases h4 : c.checkpointTrigger < c.walSegment <;>
  by_cases h5 : c.hardBackpressure < c.checkpointTrigger + c.walSegment <;>
  by_cases h6 : c.frameCache < 4 * c.maxChunk <;>
  simp [h1, h2, h3, h4, h5, h6] <;> omega

theorem denied_backpressure_below_trigger_plus_segment_iff (c : Config) :
    validate c = .denied .backpressureBelowTriggerPlusSegment ↔
      minChunk ≤ c.maxChunk ∧ c.maxChunk ≤ c.walAppendLimit ∧
        c.walAppendLimit ≤ c.walSegment / 2 ∧ c.walSegment ≤ c.checkpointTrigger ∧
          c.hardBackpressure < c.checkpointTrigger + c.walSegment := by
  unfold validate
  by_cases h1 : c.maxChunk < minChunk <;>
  by_cases h2 : c.walAppendLimit < c.maxChunk <;>
  by_cases h3 : c.walSegment / 2 < c.walAppendLimit <;>
  by_cases h4 : c.checkpointTrigger < c.walSegment <;>
  by_cases h5 : c.hardBackpressure < c.checkpointTrigger + c.walSegment <;>
  by_cases h6 : c.frameCache < 4 * c.maxChunk <;>
  simp [h1, h2, h3, h4, h5, h6] <;> omega

theorem denied_frame_cache_below_working_set_iff (c : Config) :
    validate c = .denied .frameCacheBelowWorkingSet ↔
      minChunk ≤ c.maxChunk ∧ c.maxChunk ≤ c.walAppendLimit ∧
        c.walAppendLimit ≤ c.walSegment / 2 ∧ c.walSegment ≤ c.checkpointTrigger ∧
          c.checkpointTrigger + c.walSegment ≤ c.hardBackpressure ∧
            c.frameCache < 4 * c.maxChunk := by
  unfold validate
  by_cases h1 : c.maxChunk < minChunk <;>
  by_cases h2 : c.walAppendLimit < c.maxChunk <;>
  by_cases h3 : c.walSegment / 2 < c.walAppendLimit <;>
  by_cases h4 : c.checkpointTrigger < c.walSegment <;>
  by_cases h5 : c.hardBackpressure < c.checkpointTrigger + c.walSegment <;>
  by_cases h6 : c.frameCache < 4 * c.maxChunk <;>
  simp [h1, h2, h3, h4, h5, h6] <;> omega

/-! ## Violating any single inequality is refused -/

theorem rejected_of_not_coupled {c : Config} (h : ¬ Coupled c) :
    ∃ d, validate c = .denied d := by
  cases hv : validate c with
  | accepted e => exact absurd (validate_sound hv).2 h
  | denied d => exact ⟨d, rfl⟩

theorem rejects_chunk_below_minimum {c : Config} (h : c.maxChunk < minChunk) :
    ∃ d, validate c = .denied d :=
  rejected_of_not_coupled fun k => by have := k.chunk_min; omega

theorem rejects_chunk_above_append_limit {c : Config} (h : c.walAppendLimit < c.maxChunk) :
    ∃ d, validate c = .denied d :=
  rejected_of_not_coupled fun k => by have := k.chunk_le_append; omega

theorem rejects_append_limit_above_half_segment {c : Config}
    (h : c.walSegment / 2 < c.walAppendLimit) : ∃ d, validate c = .denied d :=
  rejected_of_not_coupled fun k => by have := k.append_le_half; omega

theorem rejects_trigger_below_segment {c : Config} (h : c.checkpointTrigger < c.walSegment) :
    ∃ d, validate c = .denied d :=
  rejected_of_not_coupled fun k => by have := k.segment_le_trigger; omega

theorem rejects_backpressure_below_trigger_plus_segment {c : Config}
    (h : c.hardBackpressure < c.checkpointTrigger + c.walSegment) :
    ∃ d, validate c = .denied d :=
  rejected_of_not_coupled fun k => by have := k.trigger_segment_le_hard; omega

theorem rejects_cache_below_working_set {c : Config} (h : c.frameCache < 4 * c.maxChunk) :
    ∃ d, validate c = .denied d :=
  rejected_of_not_coupled fun k => by have := k.working_set_le_cache; omega

/-! ## Decided vectors replayed by the Rust unit tests -/

def defaultConfig : Config :=
  { walSegment := 67108864, walAppendLimit := 33554432, maxChunk := 1048576,
    checkpointTrigger := 536870912, hardBackpressure := 1073741824, frameCache := 67108864 }

/-- Every inequality holds with equality. -/
def tightConfig : Config :=
  { walSegment := 131072, walAppendLimit := 65536, maxChunk := 65536,
    checkpointTrigger := 131072, hardBackpressure := 262144, frameCache := 262144 }

theorem default_accepted : validate defaultConfig = .accepted defaultConfig := by decide

theorem tight_accepted : validate tightConfig = .accepted tightConfig := by decide

theorem vector_chunk_below_minimum :
    validate { tightConfig with maxChunk := 65535 } = .denied .chunkBelowMinimum := by decide

theorem vector_chunk_exceeds_append_limit :
    validate { tightConfig with walAppendLimit := 65535 } =
      .denied .chunkExceedsAppendLimit := by decide

theorem vector_append_limit_exceeds_half_segment :
    validate { tightConfig with walSegment := 131071 } =
      .denied .appendLimitExceedsHalfSegment := by decide

theorem vector_checkpoint_trigger_below_segment :
    validate { tightConfig with checkpointTrigger := 131071 } =
      .denied .checkpointTriggerBelowSegment := by decide

theorem vector_backpressure_below_trigger_plus_segment :
    validate { tightConfig with hardBackpressure := 262143 } =
      .denied .backpressureBelowTriggerPlusSegment := by decide

theorem vector_frame_cache_below_working_set :
    validate { tightConfig with frameCache := 262143 } =
      .denied .frameCacheBelowWorkingSet := by decide

end StoreBudgetEnvelope
