/-!
# A set member's adds, observed and removed

proof-mirror: crates/worth-merge-algebra/src/reconciler/set_member.rs:6-36 sha256:4ffd4782c8901b241d1bed44c6afbd003197fc6b35cfeae985d74e67e85774c3
proof-mirror: crates/worth-merge-algebra/src/reconciler/set_member.rs:112-121 sha256:497bf15b4326b5e718501feb5b4c90d56345845fa367c8654a9e057cec99b2c4
proof-mirror: crates/worth-merge-algebra/src/reconciler/set_member.rs:123-168 sha256:5311b78000fb5c869ab8645407d4f793b7f51f1697edec8738ef6eaddc655ee2
proof-mirror: crates/worth-merge-algebra/src/reconciler/set_member.rs:192-229 sha256:94be855dc2b0c467988206e0e449e8679089a65e16f9599a23eb70faeabd9cef
proof-mirror: crates/worth-merge-algebra/src/reconciler/set_member.rs:231-262 sha256:416f059808c17427bca8a843f72454b1b15f9a353d72ec03b30e7f5a0fdfc193
proof-mirror: crates/worth-merge-algebra/src/reconciler/set_member.rs:284-333 sha256:85c338536902554539e653ae5975cb13bf99d93fe4e3e7cd1cf432d9aaf569bf

Models `reconcile_member` and `admit_union_only`
(`crates/worth-merge-algebra/src/reconciler/set_member.rs`). A tag is one add;
its identity is the one the add was issued.

* `causal_readd_stands`: a remove consumes only the adds it saw.
* `member_symmetric`, `union_only_symmetric`: exchanging the sides changes
  nothing, under every rule.
* `member_one_sided`, `union_only_one_sided`: a side that changed nothing leaves
  the other side's membership.
* `race_conflicts_by_default`: an add and a remove that did not see each other
  are reported, not resolved.
* `removal_forbidden_iff`: a set that only grows refuses exactly a removal.
-/
namespace SemanticGit.MergeAlgebra

/-- Rust `TagPresence`. -/
structure Tag where
  tag : Nat
  base : Bool
  target : Bool
  source : Bool
deriving DecidableEq, Repr

/-- Rust `ConcurrentRule`. -/
inductive Rule where
  | conflict
  | addWins
  | removeWins
deriving DecidableEq, Repr

def Tag.exchanged (p : Tag) : Tag := { p with target := p.source, source := p.target }

def Tag.addedByTarget (p : Tag) : Bool := p.target && !p.base && !p.source
def Tag.addedBySource (p : Tag) : Bool := p.source && !p.base && !p.target
def Tag.removedByTarget (p : Tag) : Bool := p.base && !p.target
def Tag.removedBySource (p : Tag) : Bool := p.base && !p.source

/-- `(T ∩ S) ∪ (T \ B) ∪ (S \ B)`. -/
def Tag.kept (p : Tag) : Bool :=
  (p.target && p.source) || (p.target && !p.base) || (p.source && !p.base)

/-- Rust `survivors`. -/
def survivors (tags : List Tag) (dropTarget dropSource : Bool) : List Nat :=
  (tags.filter fun p =>
    p.kept && !(dropTarget && p.addedByTarget) && !(dropSource && p.addedBySource)).map (·.tag)

def targetRaced (tags : List Tag) : Bool :=
  tags.any (·.addedByTarget) && tags.any (·.removedBySource)

def sourceRaced (tags : List Tag) : Bool :=
  tags.any (·.addedBySource) && tags.any (·.removedByTarget)

/-- Rust `reconcile_member`. `none` is `ConcurrentAddRemove`. -/
def reconcileMember (tags : List Tag) : Rule → Option (List Nat)
  | .conflict =>
    if targetRaced tags || sourceRaced tags then none else some (survivors tags false false)
  | .addWins => some (survivors tags false false)
  | .removeWins => some (survivors tags (targetRaced tags) (sourceRaced tags))

/-- Rust `admit_union_only`. `none` is `RemovalForbidden`. -/
def admitUnionOnly (tags : List Tag) : Option (List Nat) :=
  if tags.any fun p => p.base && (!p.target || !p.source) then none
  else some ((tags.filter fun p => p.target || p.source).map (·.tag))

theorem targetRaced_exchanged (tags : List Tag) :
    targetRaced (tags.map Tag.exchanged) = sourceRaced tags := by
  simp [targetRaced, sourceRaced, List.any_map, Function.comp_def, Tag.exchanged,
    Tag.addedByTarget, Tag.addedBySource, Tag.removedByTarget, Tag.removedBySource]

theorem sourceRaced_exchanged (tags : List Tag) :
    sourceRaced (tags.map Tag.exchanged) = targetRaced tags := by
  simp [targetRaced, sourceRaced, List.any_map, Function.comp_def, Tag.exchanged,
    Tag.addedByTarget, Tag.addedBySource, Tag.removedByTarget, Tag.removedBySource]

theorem survivors_exchanged (tags : List Tag) (a b : Bool) :
    survivors (tags.map Tag.exchanged) a b = survivors tags b a := by
  induction tags with
  | nil => rfl
  | cons p rest ih =>
    simp only [survivors, List.map_cons, List.filter_cons] at ih ⊢
    have same :
        ((p.exchanged).kept && !(a && (p.exchanged).addedByTarget)
          && !(b && (p.exchanged).addedBySource))
        = (p.kept && !(b && p.addedByTarget) && !(a && p.addedBySource)) := by
      rcases p with ⟨tag, base, target, source⟩
      cases base <;> cases target <;> cases source <;> cases a <;> cases b <;> rfl
    rw [same]
    split
    · simp only [List.map_cons, ih]; rfl
    · exact ih

theorem member_symmetric (tags : List Tag) (rule : Rule) :
    reconcileMember (tags.map Tag.exchanged) rule = reconcileMember tags rule := by
  cases rule <;>
    simp [reconcileMember, targetRaced_exchanged, sourceRaced_exchanged, survivors_exchanged,
      Bool.or_comm]

theorem union_only_symmetric (tags : List Tag) :
    admitUnionOnly (tags.map Tag.exchanged) = admitUnionOnly tags := by
  have removal : ((tags.map Tag.exchanged).any fun p => p.base && (!p.target || !p.source))
      = tags.any fun p => p.base && (!p.target || !p.source) := by
    simp [List.any_map, Function.comp_def, Tag.exchanged, Bool.or_comm]
  have live : ((tags.map Tag.exchanged).filter fun p => p.target || p.source).map (·.tag)
      = (tags.filter fun p => p.target || p.source).map (·.tag) := by
    induction tags with
    | nil => rfl
    | cons p rest ih =>
      have ih := ih (by simp [List.any_map, Function.comp_def, Tag.exchanged, Bool.or_comm])
      simp only [List.map_cons, List.filter_cons, Tag.exchanged] at ih ⊢
      rw [Bool.or_comm p.source p.target]
      split
      · simp only [List.map_cons, ih]
      · exact ih
  simp only [admitUnionOnly, removal, live]

/-- The target holds exactly what the base held. -/
def TargetIdle (tags : List Tag) : Prop := ∀ p ∈ tags, p.target = p.base

theorem idle_not_raced {tags : List Tag} (idle : TargetIdle tags) :
    targetRaced tags = false ∧ sourceRaced tags = false := by
  have adds : tags.any (·.addedByTarget) = false := by
    rw [List.any_eq_false]
    intro p hp
    simp [Tag.addedByTarget, idle p hp]
  have removes : tags.any (·.removedByTarget) = false := by
    rw [List.any_eq_false]
    intro p hp
    simp [Tag.removedByTarget, idle p hp]
  exact ⟨by simp [targetRaced, adds], by simp [sourceRaced, removes]⟩

theorem member_one_sided {tags : List Tag} (idle : TargetIdle tags) (rule : Rule) :
    reconcileMember tags rule = some ((tags.filter (·.source)).map (·.tag)) := by
  obtain ⟨t, s⟩ := idle_not_raced idle
  have live : survivors tags false false = (tags.filter (·.source)).map (·.tag) := by
    unfold survivors
    congr 1
    apply List.filter_congr
    intro p hp
    have := idle p hp
    rcases p with ⟨tag, base, target, source⟩
    simp only at this
    subst this
    cases target <;> cases source <;> rfl
  cases rule <;> simp [reconcileMember, t, s, live]

theorem union_only_one_sided {tags : List Tag} (idle : TargetIdle tags) {live : List Nat}
    (h : admitUnionOnly tags = some live) : live = (tags.filter (·.source)).map (·.tag) := by
  unfold admitUnionOnly at h
  split at h
  · cases h
  · rename_i grows
    cases h
    congr 1
    apply List.filter_congr
    intro p hp
    have same := idle p hp
    simp only [Bool.not_eq_true, List.any_eq_false] at grows
    have := grows p hp
    rcases p with ⟨tag, base, target, source⟩
    simp only at same this
    subst same
    cases target <;> cases source <;> simp_all

/-- S3. The target saw the old add gone and added again, with the remove its own
or already merged. A remove that did not see the new add races it. -/
theorem causal_readd_stands :
    reconcileMember [⟨1, true, false, true⟩, ⟨2, false, true, false⟩] .conflict = some [2] ∧
    reconcileMember [⟨2, false, true, false⟩] .removeWins = some [2] ∧
    reconcileMember [⟨1, true, false, false⟩, ⟨2, false, true, false⟩] .conflict = none ∧
    reconcileMember [⟨1, true, false, false⟩, ⟨2, false, true, false⟩] .addWins = some [2] ∧
    reconcileMember [⟨1, true, false, false⟩, ⟨2, false, true, false⟩] .removeWins = some [] := by
  decide

theorem race_conflicts_by_default {tags : List Tag}
    (race : (targetRaced tags || sourceRaced tags) = true) :
    reconcileMember tags .conflict = none := by
  simp [reconcileMember, race]

theorem removal_forbidden_iff (tags : List Tag) :
    admitUnionOnly tags = none ↔
      ∃ p ∈ tags, p.removedByTarget = true ∨ p.removedBySource = true := by
  unfold admitUnionOnly
  split
  · rename_i removal
    simp only [true_iff]
    obtain ⟨p, hp, gone⟩ := List.any_eq_true.mp removal
    refine ⟨p, hp, ?_⟩
    rcases p with ⟨tag, base, target, source⟩
    cases base <;> cases target <;> cases source <;>
      simp_all [Tag.removedByTarget, Tag.removedBySource]
  · rename_i grows
    simp only [reduceCtorEq, false_iff, not_exists, not_and]
    intro p hp gone
    apply grows
    refine List.any_eq_true.mpr ⟨p, hp, ?_⟩
    rcases p with ⟨tag, base, target, source⟩
    cases base <;> cases target <;> cases source <;>
      simp_all [Tag.removedByTarget, Tag.removedBySource]

end SemanticGit.MergeAlgebra
