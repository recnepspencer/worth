/-!
Naming precedence is evaluated on origin-qualified lineage evidence. Resolution
of a record's authored fields occurs only after the lineage decision.

proof-mirror: crates/worth-merge-algebra/src/naming.rs:35-49 sha256:5d21839bcdde2aaee6396e892581b9db3d56f7f01e52021f80822016daec375a
proof-mirror: crates/worth-relational-lineage/src/lineage/index/entry.rs:249-252 sha256:20b8022d2373e011aed55d2d70f76fb4c31ad8f0d63b928ca84fa0f860371407
proof-mirror: crates/worth-relational-lineage/src/lineage/access/name_resolution.rs:92-107 sha256:75e30505cceebb56e8f27df402f566cb59d886ca7fb805d51fecfb64a073cec4
proof-mirror: crates/worth-relational-durability/src/durability/authority/runtime_rebuild/history_parity.rs:91-92 sha256:c313863422331790e1d3e5a604e3085e48eb26d6cde9de60b9b2792edc012631
-/

namespace SemanticGit.NamingMerge

inductive Verdict where
  | keep | carry | reconcileFields | conflict
  deriving DecidableEq

def decideNaming (targetLineage sourceLineage sameLineage targetAmend sourceAmend : Bool) :
    Verdict :=
  if sameLineage then .reconcileFields
  else if (targetLineage && (sourceLineage || sourceAmend)) || (sourceLineage && targetAmend)
    then .conflict
  else if sourceLineage then .carry
  else if targetLineage then .keep
  else .reconcileFields

theorem split_precedes_amend :
    decideNaming false true false true false = .conflict ∧
    decideNaming true false false false true = .conflict := by
  decide

theorem same_origin_has_no_duplicate_birth (target source left right : Bool) :
    decideNaming target source true left right = .reconcileFields := by
  rfl

theorem one_sided_lineage_is_carried :
    decideNaming false true false false false = .carry := by
  rfl

theorem without_lineage_reconcile_fields (same targetAmend sourceAmend : Bool) :
    decideNaming false false same targetAmend sourceAmend = .reconcileFields := by
  cases same <;> rfl

/-- A projected binding keyed by a persistent name. Native allocation is
abstracted to a holder rank. The transition is a committed choice. -/
inductive Event where
  | bind (name holder : Nat)
  | retire (name : Nat)

def apply (binding : Nat → Option Nat) (event : Event) (name : Nat) : Option Nat :=
  match event with
  | .bind key holder => if key = name then some holder else binding name
  | .retire key => if key = name then none else binding name

def fold (binding : Nat → Option Nat) (events : List Event) : Nat → Option Nat :=
  events.foldl apply binding

/-- Index loss may change which prefix was cached. The resolution for every
name agrees with a full fold of the admitted canonical event sequence. -/
theorem lineage_replay_exact (before tail : List Event) (name : Nat) :
    fold (fold (fun _ => none) before) tail name =
      fold (fun _ => none) (before ++ tail) name := by
  simp [fold, List.foldl_append]

/-- Replaying only the prefix can leave the same name active while pointing
to the wrong holder. Checking that the name is live cannot detect the drift. -/
theorem skipped_transfer_changes_binding :
    fold (fun _ => none) [.bind 1 2] 1 = some 2 ∧
    fold (fun _ => none) [.bind 1 2, .bind 1 3] 1 = some 3 := by
  decide

end SemanticGit.NamingMerge
