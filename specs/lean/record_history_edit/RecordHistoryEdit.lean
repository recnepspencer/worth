import Lean

-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/record_arena/arena/slot_lifecycle/current_slot_data.rs:109-164 sha256:673c44c63763de479d480d2bf0702e3a2560a7e92fb473268673303ea0d86467
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column.rs:125-161 sha256:608e1fbd2631016b2e41a76ee9c2ec97762056ad7ce5c733c0e42fb5d28c2647
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column.rs:275-292 sha256:12e056b9b20de3ec9c25eda595a599a3b7a298f1003b7dcca2ab3416d05aa13f

/-!
Both edits of an admitted record's metadata suffix share its selected outer
column path. A same-version update replaces the final live entry. A later
version retires that entry, when present, and appends the incoming entry.
-/
namespace RecordHistoryEdit

structure Entry where
  version : Nat
  retirement : Option Nat
  payload : Nat
  deriving DecidableEq, Repr

structure Edit where
  replacement : Option (Nat × Entry)
  appended : Option Entry

def plan (suffix : List Entry) (incoming : Entry) : Edit :=
  match suffix.getLast? with
  | none => ⟨none, some incoming⟩
  | some last =>
    if last.version = incoming.version ∧ last.retirement = none then
      ⟨some (suffix.length - 1, incoming), none⟩
    else
      ⟨some (suffix.length - 1, { last with retirement := some incoming.version }), some incoming⟩

def apply (suffix : List Entry) (edit : Edit) : List Entry :=
  let replaced := match edit.replacement with
    | none => suffix
    | some (index, entry) => suffix.set index entry
  match edit.appended with
  | none => replaced
  | some entry => replaced ++ [entry]

def reference (suffix : List Entry) (incoming : Entry) : List Entry :=
  match suffix.getLast? with
  | none => suffix ++ [incoming]
  | some last =>
    if last.version = incoming.version ∧ last.retirement = none then
      suffix.set (suffix.length - 1) incoming
    else
      suffix.set (suffix.length - 1) { last with retirement := some incoming.version } ++ [incoming]

theorem replace_then_append_matches_reference (suffix : List Entry) (incoming : Entry) :
    apply suffix (plan suffix incoming) = reference suffix incoming := by
  unfold plan reference
  split
  · rfl
  · split <;> rfl

/-- One outer carrier selection and at most one write of each inner edit. -/
def steps (edit : Edit) : Nat :=
  1 + (if edit.replacement.isSome then 1 else 0) + (if edit.appended.isSome then 1 else 0)

theorem bounded_suffix_edits (suffix : List Entry) (incoming : Entry) :
    steps (plan suffix incoming) ≤ 3 := by
  unfold steps
  repeat (first | split | omega)

def first : Entry := ⟨7, none, 1⟩
def second : Entry := ⟨8, none, 2⟩
def coalesced : Entry := ⟨8, none, 3⟩

theorem later_version_retires_and_appends :
    apply [first] (plan [first] second) = [⟨7, some 8, 1⟩, second] := by decide

theorem same_version_replaces_terminal_entry :
    apply [⟨7, some 8, 1⟩, second] (plan [⟨7, some 8, 1⟩, second] coalesced) =
      [⟨7, some 8, 1⟩, coalesced] := by decide

theorem always_append_mutant :
    [⟨7, some 8, 1⟩, second, coalesced] ≠
      apply [⟨7, some 8, 1⟩, second] (plan [⟨7, some 8, 1⟩, second] coalesced) := by decide

end RecordHistoryEdit
