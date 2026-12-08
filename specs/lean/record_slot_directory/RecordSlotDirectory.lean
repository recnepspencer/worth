import Lean

-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/record_arena/arena/slot_directory.rs:71-78 sha256:6bacdcdca1e018cacc40c189d8ffcbd4ba451eb26234fa8729bedd5d158b5953
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/record_arena/arena/slot_directory.rs:101-147 sha256:887b47380af7b9703a406a8c7480947e417374e97016ab8aece3cf88c204bcf5

-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/record_arena/arena/slot_directory.rs:88-98 sha256:34d8417ae76f44bd0640e4654e94e994545e4da2d74165a61bbef72ebe865e56
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/record_arena/arena/merge.rs:82-87 sha256:c911842a45fbef781f71036fe22b6ca5eae46eb2f7a51c3889ac3a22f0671291
namespace RecordSlotDirectory

/-- Model map lookup by its point semantics. The physical column supplies its length. -/
structure Directory where
  physicalLength : Nat
  densePrefix : Nat
  mapped : Nat → Option Nat

def Sound (d : Directory) : Prop :=
  d.densePrefix ≤ d.physicalLength ∧
    ∀ slot, slot < d.densePrefix → d.mapped slot = some slot

def empty : Directory := ⟨0, 0, fun _ => none⟩

def lookup (d : Directory) (slot : Nat) : Option Nat :=
  if slot < d.densePrefix then some slot else d.mapped slot

/-- Persistent map update after both row append and map insertion succeeded. -/
def insert (d : Directory) (slot : Nat) : Directory :=
  ⟨d.physicalLength + 1,
    if d.densePrefix = d.physicalLength ∧ slot = d.physicalLength
      then d.densePrefix + 1 else d.densePrefix,
    fun key => if key = slot then some d.physicalLength else d.mapped key⟩

/-- An interrupted insertion may append the physical row without publishing its mapping. -/
def appendUnmapped (d : Directory) : Directory :=
  { d with physicalLength := d.physicalLength + 1 }

def remove (d : Directory) (slot : Nat) : Directory :=
  ⟨d.physicalLength, min d.densePrefix slot,
    fun key => if key = slot then none else d.mapped key⟩

theorem empty_sound : Sound empty := by simp [Sound, empty]

theorem lookup_eq_map (d : Directory) (sound : Sound d) (slot : Nat) :
    lookup d slot = d.mapped slot := by
  unfold lookup
  split
  · exact (sound.2 slot ‹_›).symm
  · rfl

theorem insert_sound (d : Directory) (sound : Sound d) (slot : Nat)
    (vacant : d.mapped slot = none) : Sound (insert d slot) := by
  have absent : d.densePrefix ≤ slot := by
    by_cases present : slot < d.densePrefix
    · have contradiction := sound.2 slot present
      rw [vacant] at contradiction
      contradiction
    · exact Nat.le_of_not_gt present
  rcases sound with ⟨bounded, lower⟩
  unfold Sound insert
  dsimp
  split
  · rename_i extend
    rcases extend with ⟨atEnd, placed⟩
    constructor
    · omega
    · intro key inside
      by_cases hit : key = slot
      · simp [hit, placed]
      · simp [hit, lower key (by omega)]
  · constructor
    · omega
    · intro key inside
      have miss : key ≠ slot := by omega
      simp [miss, lower key inside]

theorem interrupted_insert_sound (d : Directory) (sound : Sound d) :
    Sound (appendUnmapped d) := by
  exact ⟨Nat.le.step sound.1, sound.2⟩

theorem remove_sound (d : Directory) (sound : Sound d) (slot : Nat) :
    Sound (remove d slot) := by
  refine ⟨Nat.le_trans (Nat.min_le_left _ _) sound.1, ?_⟩
  intro key inside
  dsimp [remove] at inside ⊢
  have beforeSlot := Nat.lt_of_lt_of_le inside (Nat.min_le_right _ _)
  have beforeEnd := Nat.lt_of_lt_of_le inside (Nat.min_le_left _ _)
  simp [Nat.ne_of_lt beforeSlot, sound.2 key beforeEnd]

/-- Count the prefix comparison and the authoritative map nodes inspected. -/
def lookupSteps (d : Directory) (slot : Nat) (mapSteps : Nat) : Nat :=
  1 + if slot < d.densePrefix then 0 else mapSteps

theorem dense_lookup_one_step (d : Directory) (slot mapSteps : Nat)
    (dense : slot < d.densePrefix) : lookupSteps d slot mapSteps = 1 := by
  simp [lookupSteps, dense]

theorem sparse_lookup_one_extra_step (d : Directory) (slot mapSteps : Nat)
    (outside : d.densePrefix ≤ slot) : lookupSteps d slot mapSteps = mapSteps + 1 := by
  simp [lookupSteps, Nat.not_lt_of_ge outside, Nat.add_comm]

def twoRows : Directory := insert (insert empty 0) 1
def withdrawn : Directory := remove twoRows 0
def rebound : Directory := insert withdrawn 0

example : lookup twoRows 1 = some 1 := by decide
example : lookup withdrawn 0 = none := by decide
example : lookup rebound 0 = some 2 := by decide
example : lookup rebound 1 = some 1 := by decide

/-- Retaining the original prefix after a removal would return the orphaned row. -/
example : lookup { withdrawn with densePrefix := twoRows.densePrefix } 0 ≠
    withdrawn.mapped 0 := by decide

/-- Physical length cannot stand in for the prefix of an explicitly sparse arena. -/
example : lookup { (insert empty 40) with densePrefix := 1 } 0 ≠
    (insert empty 40).mapped 0 := by decide


/-- A complete dense directory has exactly its zero-based physical coordinates. -/
def CompleteDense (d : Directory) : Prop :=
  d.densePrefix = d.physicalLength ∧
    ∀ key, d.mapped key = if key < d.physicalLength then some key else none

theorem dense_source_matches_canonical_append (prior source : Directory)
    (old : CompleteDense prior) (new : CompleteDense source)
    (successorLength : source.physicalLength = prior.physicalLength + 1) (key : Nat) :
    source.mapped key = (insert prior prior.physicalLength).mapped key := by
  rw [new.2 key, successorLength]
  simp only [insert]
  by_cases hit : key = prior.physicalLength
  · simp [hit]
  · simp only [hit, ite_false, old.2 key]
    by_cases before : key < prior.physicalLength
    · simp [before, Nat.lt_succ_of_lt before]
    · have beyond : ¬key < prior.physicalLength + 1 := by omega
      simp [before, beyond]

/-- An overlay with the same length but a different active mapping is ineligible. -/
example : (remove twoRows 0).densePrefix ≠ (remove twoRows 0).physicalLength := by decide


end RecordSlotDirectory
