/-!
# A receipt's parents and their projection from World

proof-mirror: crates/worth-relational-contracts/src/history/data/receipt_parents/kernel/mod.rs:33-38 sha256:bfbc73a6a7d3af3ab867acb4de6e0551cc0766fafc627f7c3ed121a1b37d31b9
proof-mirror: crates/worth-relational-contracts/src/history/data/receipt_parents/kernel/mod.rs:148-166 sha256:0a7131312af062bc7f2065bde3ef891f41964d83c4887ff542631927c309ee36
proof-mirror: crates/worth-relational-contracts/src/history/data/receipt_parents/kernel/mod.rs:168-189 sha256:57248e320ed3b64baae662d22c19aaa9fc73c114915ef22de5da1b84d585a08b
proof-mirror: crates/worth-relational-contracts/src/history/data/receipt_parents/kernel/mod.rs:191-217 sha256:d208fc344d932b167462852a734ed3d70d9924af26d2360f14565f58de7040b6
proof-mirror: crates/worth-relational-contracts/src/history/data/receipt_parents/kernel/mod.rs:219-236 sha256:327178b650e1fe920497b83390e27dbc4b3cce9e0975c941af04f8ebdb8856f3
proof-mirror: crates/worth-relational-contracts/src/history/data/receipt_parents/kernel/mod.rs:238-250 sha256:3d9a722e47d7547c114c98fd474206c4cb9fc739fd7cc43e94a4efd53ed5a353
proof-mirror: crates/worth-relational-contracts/src/history/data/receipt_parents/kernel/mod.rs:269-303 sha256:8629883c5bbe308fabec3294b51d5320271018098d5c732a4106795cfa41846d
proof-mirror: crates/worth-relational-contracts/src/history/data/receipt_parents.rs:139-145 sha256:1a82118dee3a58c4932305f1ffd97cd76e0ca7ca71355b1c647d4d76d7986fac
proof-mirror: crates/worth-relational-contracts/src/history/data/coordinates.rs:6-6 sha256:e52d6a3ca3ee1591dd292773c98e6279bd7124b7ab51a679fa5a29c6ada3ed31

`Parents` mirrors the Rust `ParentShape` and the functions below mirror the
checked doors of `ReceiptParents`, over abstract commit ids. World owns its
own parent record, which always names two distinct World commits. Several
World commits can select one Relational commit, because World may advance a
non-Relational component alone; the projection law says what Relational
records in that case.
-/
namespace SemanticGit.ReceiptParents

variable {Commit World : Type}

/-- Rust `ParentShape`. `merge` alone does not force distinctness; `Valid` does. -/
inductive Parents (Commit : Type) where
  | root
  | linear (parent : Commit)
  | merge (mainline source : Commit)
deriving DecidableEq, Repr

namespace Parents

/-- The ordered list a receipt reads as and serializes as. -/
def toList : Parents Commit → List Commit
  | root => []
  | linear parent => [parent]
  | merge mainline source => [mainline, source]

def mainline : Parents Commit → Option Commit
  | root => none
  | linear parent => some parent
  | merge mainline _ => some mainline

def mergeSource : Parents Commit → Option Commit
  | root => none
  | linear _ => none
  | merge _ source => some source

end Parents

/-- At most two parents, none repeated. -/
def ValidList (ids : List Commit) : Prop := ids.length ≤ 2 ∧ ids.Nodup

def Valid (parents : Parents Commit) : Prop := ValidList parents.toList

variable [DecidableEq Commit]

/-- Rust `ReceiptParents::merge`. -/
def mergeOf (mainline source : Commit) : Option (Parents Commit) :=
  if mainline = source then none else some (.merge mainline source)

/-- Rust `ReceiptParents::from_world_parents`. -/
def fromWorldParents (mainline source : Commit) : Parents Commit :=
  match mergeOf mainline source with
  | some merged => merged
  | none => .linear mainline

/-- Rust `ReceiptParents::followed_by`. -/
def followedBy : Parents Commit → Commit → Option (Parents Commit)
  | .root, next => some (.linear next)
  | .linear mainline, next => mergeOf mainline next
  | .merge _ _, _ => none

/-- Rust `ReceiptParents::from_ordered`. -/
def fromOrdered : List Commit → Option (Parents Commit)
  | [] => some .root
  | [parent] => some (.linear parent)
  | [mainline, source] => mergeOf mainline source
  | _ :: _ :: _ :: _ => none

/-- The decoder's fold: append each element, stop at the first refusal. -/
def decode : List Commit → Parents Commit → Option (Parents Commit)
  | [], parents => some parents
  | next :: rest, parents => (followedBy parents next).bind (decode rest)

/-! ## Every checked door yields a valid list -/

theorem merge_valid {mainline source : Commit} {parents : Parents Commit}
    (h : mergeOf mainline source = some parents) :
    mainline ≠ source ∧ Valid parents ∧ parents.toList = [mainline, source] := by
  unfold mergeOf at h
  split at h
  · cases h
  · rename_i distinct
    cases h
    exact ⟨distinct, by simp [Valid, ValidList, Parents.toList, distinct], rfl⟩

theorem merge_refuses_itself (commit : Commit) : mergeOf commit commit = none := by
  simp [mergeOf]

theorem from_ordered_some_iff_valid (ids : List Commit) :
    (∃ parents, fromOrdered ids = some parents ∧ Valid parents ∧ parents.toList = ids)
      ↔ ValidList ids := by
  constructor
  · rintro ⟨parents, _, valid, rfl⟩
    exact valid
  · intro valid
    match ids, valid with
    | [], valid => exact ⟨.root, rfl, valid, rfl⟩
    | [parent], valid => exact ⟨.linear parent, rfl, valid, rfl⟩
    | [mainline, source], valid =>
      have distinct : mainline ≠ source := by simpa [ValidList] using valid
      exact ⟨.merge mainline source, by simp [fromOrdered, mergeOf, distinct], valid, rfl⟩
    | _ :: _ :: _ :: _, valid => simp [ValidList] at valid

theorem from_ordered_none_iff_invalid (ids : List Commit) :
    fromOrdered ids = none ↔ ¬ ValidList ids := by
  match ids with
  | [] => simp [fromOrdered, ValidList]
  | [_] => simp [fromOrdered, ValidList]
  | [mainline, source] =>
    by_cases same : mainline = source <;> simp [fromOrdered, mergeOf, ValidList, same]
  | _ :: _ :: _ :: _ => simp [fromOrdered, ValidList]

/-! ## The decoder admits exactly what `from_ordered` admits -/

theorem decode_eq_from_ordered (ids : List Commit) : decode ids .root = fromOrdered ids := by
  match ids with
  | [] => rfl
  | [_] => rfl
  | [mainline, source] =>
    by_cases same : mainline = source <;>
      simp [decode, followedBy, fromOrdered, mergeOf, same]
  | mainline :: source :: _ :: _ =>
    by_cases same : mainline = source <;>
      simp [decode, followedBy, fromOrdered, mergeOf, same]

theorem wire_round_trip {parents : Parents Commit} (valid : Valid parents) :
    decode parents.toList .root = some parents := by
  rw [decode_eq_from_ordered]
  cases parents with
  | root => rfl
  | linear _ => rfl
  | merge mainline source =>
    have distinct : mainline ≠ source := by simpa [Valid, ValidList, Parents.toList] using valid
    simp [Parents.toList, fromOrdered, mergeOf, distinct]

/-! ## World projection -/

theorem from_world_parents_valid (mainline source : Commit) :
    Valid (fromWorldParents mainline source) := by
  by_cases same : mainline = source <;>
    simp [fromWorldParents, mergeOf, same, Valid, ValidList, Parents.toList]

/-- World's parent record: two distinct World commits. -/
structure MergeParents (World : Type) where
  mainline : World
  source : World
  distinct : mainline ≠ source

/-- What Relational records for a World merge. -/
def project (select : World → Commit) (parents : MergeParents World) : Parents Commit :=
  fromWorldParents (select parents.mainline) (select parents.source)

/-- Two distinct World parents selecting one commit leave exactly that parent. -/
theorem project_dedups_shared_commit (select : World → Commit) (parents : MergeParents World)
    (shared : select parents.mainline = select parents.source) :
    (project select parents).toList = [select parents.mainline]
      ∧ (project select parents).toList.length = 1
      ∧ (project select parents).mergeSource = none
      ∧ Valid (project select parents) := by
  refine ⟨?_, ?_, ?_, from_world_parents_valid _ _⟩ <;>
    simp [project, fromWorldParents, mergeOf, shared, Parents.toList, Parents.mergeSource]

/-- Otherwise Relational keeps both, mainline first. -/
theorem project_keeps_distinct_commits (select : World → Commit) (parents : MergeParents World)
    (distinct : select parents.mainline ≠ select parents.source) :
    (project select parents).toList = [select parents.mainline, select parents.source]
      ∧ (project select parents).mergeSource = some (select parents.source)
      ∧ Valid (project select parents) := by
  refine ⟨?_, ?_, from_world_parents_valid _ _⟩ <;>
    simp [project, fromWorldParents, mergeOf, distinct, Parents.toList, Parents.mergeSource]

/-- Deduplication never changes which commit the merge continues. -/
theorem project_mainline (select : World → Commit) (parents : MergeParents World) :
    (project select parents).mainline = some (select parents.mainline) := by
  by_cases same : select parents.mainline = select parents.source <;>
    simp [project, fromWorldParents, mergeOf, same, Parents.mainline]

/-- The shared case is reachable, so the law above is not vacuous. -/
theorem shared_commit_reachable :
    ∃ (select : Bool → Nat) (parents : MergeParents Bool),
      select parents.mainline = select parents.source
        ∧ (project select parents).toList = [select parents.mainline] :=
  ⟨fun _ => 7, ⟨true, false, by decide⟩, rfl, rfl⟩

end SemanticGit.ReceiptParents
