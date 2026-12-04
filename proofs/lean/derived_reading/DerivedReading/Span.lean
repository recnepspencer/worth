-- proof-mirror: crates/worth-relational-publication/src/publication/touch_window/branch_span.rs:47-231 sha256:c474e49aa6a472ca07ee17fad68066f94ed2e169762dfb54f06d88597b8e7d05
/-
When a kept answer may still be given.

`CommitTouchFeed::span_verdict` follows first parents back to the commit a
reading was kept at. Each envelope describes the change from its first parent,
including at a merge. `untouched` requires a fully retained, exact span which
does not intersect the footprint.
-/
namespace DerivedReading.Span

inductive Verdict where
  | untouched
  | touched
  | unretained
deriving DecidableEq, Repr

/-- A retained commit. `touches` is `none` where they are not exact. -/
structure Commit (τ : Type) where
  touches : Option (List τ)
  parents : List Nat

/-- What is retained; `none` is missing history. -/
abbrev History (τ : Type) := Nat → Option (Commit τ)

def walk {τ : Type} (h : History τ) (intersects : τ → Bool) (after : Nat) :
    Nat → Nat → Verdict
  | 0, _ => .unretained
  | n + 1, current =>
    match h current with
    | none => .unretained
    | some ⟨none, _⟩ => .unretained
    | some ⟨some touches, parents⟩ =>
      if touches.any intersects then .touched
      else match parents with
        | parent :: _ => if parent = after then .untouched else walk h intersects after n parent
        | [] => .unretained

def verdict {τ : Type} (h : History τ) (intersects : τ → Bool) (after through bound : Nat) :
    Verdict :=
  if after = through then .untouched else walk h intersects after bound through

/-- Every first-parent commit of `(after, through]` is retained, exact and apart
from the footprint. -/
inductive Clear {τ : Type} (h : History τ) (intersects : τ → Bool) (after : Nat) : Nat → Prop
  | start : Clear h intersects after after
  | commit {current parent : Nat} {touches : List τ} {otherParents : List Nat} :
      h current = some ⟨some touches, parent :: otherParents⟩ →
      (∀ t ∈ touches, intersects t = false) →
      Clear h intersects after parent →
      Clear h intersects after current

theorem walk_untouched {τ : Type} {h : History τ} {intersects : τ → Bool} {after : Nat} :
    ∀ (n current : Nat), walk h intersects after n current = .untouched →
      Clear h intersects after current
  | 0, _, hw => by simp [walk] at hw
  | n + 1, current, hw => by
    simp only [walk] at hw
    split at hw
    · cases hw
    · cases hw
    · rename_i touches parents hc
      split at hw
      · cases hw
      · rename_i apart
        have clear : ∀ t ∈ touches, intersects t = false := by
          intro t ht
          cases hi : intersects t
          · rfl
          · exact absurd (List.any_eq_true.mpr ⟨t, ht, hi⟩) apart
        split at hw
        · rename_i parent otherParents
          split at hw
          · rename_i hp
            subst hp
            exact .commit hc clear .start
          · exact .commit hc clear (walk_untouched n parent hw)
        · cases hw

theorem verdict_untouched {τ : Type} {h : History τ} {intersects : τ → Bool}
    {after through bound : Nat} (hv : verdict h intersects after through bound = .untouched) :
    Clear h intersects after through := by
  simp only [verdict] at hv
  split at hv
  · rename_i he
    subst he
    exact .start
  · exact walk_untouched _ _ hv

/-- A commit apart from what an observation read leaves it as it was. -/
def Frames {τ α : Type} (h : History τ) (intersects : τ → Bool) (observe : Nat → α) : Prop :=
  ∀ current parent touches otherParents, h current = some ⟨some touches, parent :: otherParents⟩ →
    (∀ t ∈ touches, intersects t = false) → observe current = observe parent

/-- No stale hit: an untouched span observes what was kept. -/
theorem untouched_observes_the_same {τ α : Type} {h : History τ} {intersects : τ → Bool}
    {observe : Nat → α} (frame : Frames h intersects observe) {after through bound : Nat}
    (hv : verdict h intersects after through bound = .untouched) :
    observe through = observe after := by
  have clear := verdict_untouched hv
  clear hv
  induction clear with
  | start => rfl
  | commit hc apart _ ih => rw [frame _ _ _ _ hc apart, ih]

/-- A missing head in a nonempty span yields `unretained` at any work bound. -/
theorem missing_is_not_untouched {τ : Type} {h : History τ} {intersects : τ → Bool}
    {after through bound : Nat} (apart : after ≠ through) (missing : h through = none) :
    verdict h intersects after through bound = .unretained := by
  simp only [verdict, apart, ite_false]
  cases bound <;> simp [walk, missing]

end DerivedReading.Span
