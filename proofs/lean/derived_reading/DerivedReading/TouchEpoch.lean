-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/invariant_projection/read_basis/reading_epochs.rs:59-100 sha256:69eeb2626531785c60784ebe58521de198c7ec9e97c5d0a4ec6e1710994af9cd
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/invariant_projection/read_basis/reading_epochs.rs:200-216 sha256:97b08b2c0bacfb503abbd98a820e13035dcb7203f8f38cb90ab29d77f91ae00b
import DerivedReading.Span

namespace DerivedReading.TouchEpoch
open DerivedReading.Span

/-- For one enrolled footprint, `blocked` is the maximum of the relevant
posting epochs, the discontinuity epoch and any required aggregate gap.
An unavailable or over-budget touch delivery is represented by `none`. -/
structure Epoch where
  head : Nat
  position : Nat
  blocked : Nat

abbrev Publication := Nat × Nat

def advancesWithoutTouch {τ : Type} (h : History τ) (intersects : τ → Bool)
    (old next : Nat) : Bool :=
  match h next with
  | some ⟨some touches, parent :: _⟩ => parent == old && !(touches.any intersects)
  | _ => false

def advance {τ : Type} (h : History τ) (intersects : τ → Bool)
    (epoch : Epoch) (commit : Publication) : Epoch :=
  if commit.2 ≤ epoch.position then epoch
  else
    let blocked := if advancesWithoutTouch h intersects epoch.head commit.1
      then epoch.blocked else commit.2
    ⟨commit.1, commit.2, blocked⟩

private theorem clearStep {τ : Type} {h : History τ} {intersects : τ → Bool}
    {after old next : Nat} (clear : Clear h intersects after old)
    (step : advancesWithoutTouch h intersects old next = true) :
    Clear h intersects after next := by
  simp only [advancesWithoutTouch] at step
  split at step
  · rename_i touches parent others envelope
    have ⟨same, untouched⟩ := Bool.and_eq_true_iff.mp step
    have sameParent := beq_iff_eq.mp same
    subst parent
    refine .commit envelope ?_ clear
    intro touch member
    cases seen : intersects touch
    · rfl
    · have moved := List.any_eq_true.mpr ⟨touch, member, seen⟩
      simp [moved] at untouched
  · cases step

private theorem foldClear {τ : Type} {h : History τ} {intersects : τ → Bool}
    {after observed : Nat} (publications : List Publication) (epoch : Epoch)
    (position : observed ≤ epoch.position)
    (carry : epoch.blocked ≤ observed → Clear h intersects after epoch.head) :
    let settled := publications.foldl (advance h intersects) epoch
    settled.blocked ≤ observed → Clear h intersects after settled.head := by
  induction publications generalizing epoch with
  | nil => exact carry
  | cons commit rest ih =>
    apply ih
    · unfold advance
      split
      · exact position
      · exact Nat.le_trans position (Nat.le_of_lt (Nat.lt_of_not_ge ‹_›))
    · intro unchanged
      by_cases stale : commit.2 ≤ epoch.position
      · simp [advance, stale] at unchanged ⊢
        exact carry unchanged
      · by_cases separate : advancesWithoutTouch h intersects epoch.head commit.1 = true
        · simp [advance, stale, separate] at unchanged ⊢
          exact clearStep (carry unchanged) separate
        · simp [advance, stale, separate] at unchanged
          exact absurd unchanged (Nat.not_le.mpr (Nat.lt_of_le_of_lt position
            (Nat.lt_of_not_ge stale)))

theorem hit_observes_the_same {τ α : Type} {h : History τ} {intersects : τ → Bool}
    {observe : Nat → α} (frame : Frames h intersects observe)
    (publications : List Publication) (after observed : Nat)
    {through : Nat}
    (head : (publications.foldl (advance h intersects) ⟨after, observed, observed⟩).head = through)
    (hit : (publications.foldl (advance h intersects) ⟨after, observed, observed⟩).blocked ≤ observed) :
    observe through = observe after := by
  have clear := foldClear publications ⟨after, observed, observed⟩ (Nat.le_refl observed)
    (fun _ => Clear.start) hit
  rw [head] at clear
  clear head hit
  induction clear with
  | start => rfl
  | commit hc apart _ ih => rw [frame _ _ _ _ hc apart, ih]

end DerivedReading.TouchEpoch
