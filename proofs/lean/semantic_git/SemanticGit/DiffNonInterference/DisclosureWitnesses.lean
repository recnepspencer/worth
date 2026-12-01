import SemanticGit.DiffNonInterference

/-! ## Counterexamples to shortcuts in scoped comparisons -/
namespace SemanticGit.DiffNonInterference

open SemanticGit.MergeAlgebra

theorem raw_terms_leak :
    counterTerms true [[3], [5]] ≠ counterTerms true [[5], [3]] := by decide

/-- A field both heads hold alike, or the source alone changed. -/
def field (target source : Nat) : Sides :=
  ⟨some [0], some [target], some [source], 0, [], [], 0, 0, [], .conflict, .conflict⟩

/-- The source changed the shown subject 0. Subject 1 is hidden. -/
def alike : World := ⟨fun s => if s = 0 then field 0 5 else field 0 0, [], [0], false⟩
/-- And in this world a hidden subject too. -/
def hidden : World := ⟨fun s => if s = 0 then field 0 5 else field 0 7, [], [1, 0], false⟩
/-- One commit on both heads. -/
def still : World := ⟨fun _ => field 0 0, [], [], true⟩
/-- Only a hidden edit on the source. -/
def moved : World := ⟨fun s => if s = 1 then field 0 7 else field 0 0, [], [1], false⟩

theorem alike_paired : Paired [0] alike hidden ∧ Paired [0] still moved := by
  constructor <;> constructor <;> simp [alike, hidden, still, moved]

/-- M6a: one row per changed hidden subject. -/
def withheldRows (declared : List Nat) (w : World) : List Change × Nat :=
  (diff declared w, (w.sourceTouched.filter fun s => !discloses declared s).length)

theorem withheld_rows_leak : withheldRows [0] alike ≠ withheldRows [0] hidden := by
  decide

/-- M6b: a gate on what the commits touched instead of on what was declared. -/
def footprintGate (granted : List Nat) (w : World) : Disclosure :=
  checkPredeclared w.sourceTouched granted

theorem footprint_gate_leaks : footprintGate [0] alike ≠ footprintGate [0] hidden := by
  decide

/-- Nothing to do only where the two heads are one commit. -/
def rawTips (policy : Nat → Policy) (declared : List Nat) (w : World) : PreviewTranscript :=
  if w.oneTip then .alreadyCurrent else .preview (reported policy declared w)

theorem raw_tips_leak :
    rawTips (fun _ => .failOnConflict) [0] still ≠ rawTips (fun _ => .failOnConflict) [0] moved ∧
      previewTranscript none (fun _ => .failOnConflict) [0] [0] still =
        previewTranscript none (fun _ => .failOnConflict) [0] [0] moved := by
  decide

/-- The tips compared first: a world whose tips are one commit is never refused. -/
def tipsBeforeRefusals (cause : StaticRefusal) (w : World) : PreviewTranscript :=
  if w.oneTip then .alreadyCurrent else .refusedStatically cause

theorem tips_before_refusals_leak :
    tipsBeforeRefusals .namingMergeNotYetAdmitted still ≠
      tipsBeforeRefusals .namingMergeNotYetAdmitted moved := by
  decide

end SemanticGit.DiffNonInterference
