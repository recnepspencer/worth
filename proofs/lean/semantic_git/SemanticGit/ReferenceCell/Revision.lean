import SemanticGit.ReferenceCell

/-!
# `RevisionMonotone` (Inv 14)

Every successor a reference cell accepts, published or readmitted, is the
next generation of the same incarnation whose first parent is the current head
(`validate_successor_snapshot`); retirement and protection changes leave the
generation where it is. So `ProductRevision` never goes back.

proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/successor_validation.rs:26-67 sha256:bcd89080cf6fa5407de57a6717a5048af25524562f928743eb9725d1dc333d82
-/

namespace SemanticGit.ReferenceCell

inductive Op where
  | publish (expected : Nat) (kind : MoveKind) (decision : Option Decision) (successor mainline : Nat)
  | retire (decision : Option Decision)
  | protect (rules : Rules) (decision : Decision)
  | readmit (before successor mainline : Nat)

/-- One step of the cell: a refused step leaves it as it was. -/
def Cell.step (serving : Nat → Option Nat) (cell : Cell) : Op → Cell
  | .publish expected kind decision successor mainline =>
    match cell.publish expected kind decision serving successor mainline with
    | .ok next => next
    | .error _ => cell
  | .retire decision =>
    match cell.retire decision serving with
    | .ok next => next
    | .error _ => cell
  | .protect rules decision =>
    match cell.protect rules decision serving with
    | .ok next => next
    | .error _ => cell
  | .readmit before successor mainline => (cell.readmit before successor mainline).getD cell

theorem step_monotone (serving : Nat → Option Nat) (cell : Cell) (op : Op) :
    cell.revision ≤ (cell.step serving op).revision ∧
      (cell.step serving op).incarnation = cell.incarnation := by
  cases op with
  | publish expected kind decision successor mainline =>
    simp only [Cell.step]
    split
    · rename_i next h
      unfold Cell.publish at h
      by_cases r : cell.retired <;> simp [r] at h
      by_cases e : expected = cell.revision <;> simp [e] at h
      cases v : verifyMovePermit cell.moved kind decision serving with
      | error denial => simp [v] at h
      | ok u =>
        simp only [v] at h
        by_cases f : mainline = cell.head <;> simp [f] at h
        subst h
        simp
    · simp
  | retire decision =>
    simp only [Cell.step]
    split
    · rename_i next h
      unfold Cell.retire at h
      by_cases r : cell.retired <;> simp [r] at h
      cases v : verifyMovePermit cell.moved .retire decision serving with
      | error denial => simp [v] at h
      | ok u => simp only [v, Except.ok.injEq] at h; subst h; simp
    · simp
  | protect rules decision =>
    simp only [Cell.step]
    split
    · rename_i next h
      unfold Cell.protect at h
      by_cases r : cell.retired <;> simp [r] at h
      cases v : verifyMovePermit cell.moved .administer (some decision) serving with
      | error denial => simp [v] at h
      | ok u => simp only [v, Except.ok.injEq] at h; subst h; simp
    · simp
  | readmit before successor mainline =>
    simp only [Cell.step, Cell.readmit]
    split <;> simp

/-- `ProductRevision` never goes back and every movement advances it by one,
over any sequence of moves, retirements, protection changes and readmissions. -/
theorem RevisionMonotone (serving : Nat → Option Nat) (ops : List Op) (cell : Cell) :
    cell.revision ≤ (ops.foldl (Cell.step serving) cell).revision ∧
      (ops.foldl (Cell.step serving) cell).incarnation = cell.incarnation := by
  induction ops generalizing cell with
  | nil => simp
  | cons op rest ih =>
    simp only [List.foldl_cons]
    have one := step_monotone serving cell op
    have more := ih (cell.step serving op)
    exact ⟨Nat.le_trans one.1 more.1, more.2.trans one.2⟩

theorem movement_advances_by_one (cell next : Cell) (expected : Nat) (kind : MoveKind)
    (decision : Option Decision) (serving : Nat → Option Nat) (successor mainline : Nat)
    (published : cell.publish expected kind decision serving successor mainline = .ok next) :
    next.revision = cell.revision + 1 ∧ mainline = cell.head ∧ next.head = successor := by
  unfold Cell.publish at published
  by_cases r : cell.retired <;> simp [r] at published
  by_cases e : expected = cell.revision <;> simp [e] at published
  cases v : verifyMovePermit cell.moved kind decision serving with
  | error denial => simp [v] at published
  | ok u =>
    simp only [v] at published
    by_cases f : mainline = cell.head <;> simp [f] at published
    subst published
    exact ⟨rfl, f, rfl⟩

/-- On a branch that forbids direct writes, a reviewed merge and a recorded
movement each advance the generation by one, and a refused write leaves it. -/
theorem revision_advances_only_by_accepted_moves :
    ([Op.publish 4 .merge (some ⟨mergeScope, Abilities.ofBits 3⟩) 10 9, .readmit 5 11 10,
        .publish 6 .write none 12 11].foldl (Cell.step servingAuthority) reviewProtected).revision =
      6 := by
  decide

end SemanticGit.ReferenceCell
