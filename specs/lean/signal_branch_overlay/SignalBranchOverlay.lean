-- proof-mirror: crates/worth-signal/src/data/persistent_vector/persistent_fork.rs:17-62 sha256:c5be903362da976f04d56152666f0b06d07aa3df706bffe35cd87b2ae8ba2bbf
-- proof-mirror: crates/worth-signal/src/data/persistent_vector/fork_page.rs:25-65 sha256:6123d45b93e518459e5b43d9bc76ad7390f31b267325491cfb7e0de7f3489273
-- proof-mirror: crates/worth-signal/src/data/persistent_vector/fork_page_position.rs:7-21 sha256:f674c196d4078f9cdfb8c52e1af7cfbf08aa92a17c99f5e16d7a9cf9412f25ee
-- The indexed in-memory page representation of Signal's branch storage.
import Std

namespace SignalBranchOverlay

structure TimeM (α : Type) where
  value : α
  steps : Nat

inductive VectorRoot (α : Type)
  | exclusive (values : List α)
  | shared (base : List α) (changed : Nat → Option α)

def fork (root : VectorRoot α) : TimeM (VectorRoot α × VectorRoot α) :=
  match root with
  | .exclusive values =>
    -- Install the moved base and the empty overlay before retaining both.
    let shared := VectorRoot.shared values (fun _ => none)
    ⟨(shared, shared), 4⟩
  | shared@(.shared _ _) =>
    ⟨(shared, shared), 2⟩

theorem fork_overlay_constant_steps (root : VectorRoot α) :
    (fork root).steps ≤ 4 := by
  cases root <;> simp [fork]


structure Page (α : Type) where
  base : Nat → Option α
  baseLength : Nat
  overrides : Nat → Option α
  appended : Nat → Option α

def appendedPosition (baseLength offset : Nat) : Option Nat :=
  if offset < baseLength then none else some (offset - baseLength)

def read (page : Page α) (baseIndex offset : Nat) : Option α :=
  match appendedPosition page.baseLength offset with
  | some index => page.appended index
  | none => (page.overrides offset).orElse (fun _ => page.base baseIndex)

def replaceInherited (page : Page α) (offset : Nat) (value : α) : Page α :=
  { page with overrides := fun index =>
      if index = offset then some value else page.overrides index }

-- Interpreting a sparse page after a write agrees with updating an already
-- materialized array at that offset. The untouched case includes appends.
theorem read_after_replacing_inherited (page : Page α)
    (slot offset baseIndex : Nat) (value : α) (inherited : slot < page.baseLength) :
    read (replaceInherited page slot value) baseIndex offset =
      if offset = slot then some value else read page baseIndex offset := by
  by_cases hits : offset = slot
  · subst offset
    simp [read, replaceInherited, appendedPosition, inherited]
  · by_cases isBase : offset < page.baseLength <;>
      simp [read, replaceInherited, appendedPosition, hits, isBase]

theorem missing_override_reads_inherited_slot (page : Page α)
    (offset baseIndex : Nat) (inherited : offset < page.baseLength)
    (miss : page.overrides offset = none) :
    read page baseIndex offset = page.base baseIndex := by
  simp [read, appendedPosition, inherited, miss]

theorem appended_slots_never_fall_back (page : Page α)
    (offset firstBaseIndex secondBaseIndex : Nat) (appended : page.baseLength ≤ offset) :
    read page firstBaseIndex offset = read page secondBaseIndex offset := by
  simp [read, appendedPosition, Nat.not_lt_of_ge appended]

end SignalBranchOverlay
