import Lean

-- proof-mirror: crates/worth-relational-contracts/src/execution/request_stage.rs:9-22 sha256:46da6d4268c08bb08259a2378a77c2e5de7fecaafd4cea182a4b9df05643b8e9

namespace CommitStageSettlement

inductive Stop where
  | nested
  | concrete (code : Nat)
  deriving DecidableEq

inductive Refusal where
  | inner (code : Nat)
  | request (stop : Stop)
  | missingCallback
  deriving DecidableEq

def settle : Option Stop -> Option (Except Refusal Nat) -> Except Refusal Nat
  | none, some result => result
  | some .nested, some (.error refusal) => .error refusal
  | some stop, _ => .error (.request stop)
  | none, none => .error .missingCallback

theorem preserves_successful_body (result : Nat) :
    settle none (some (.ok result)) = .ok result := rfl

theorem nested_stop_preserves_exact_refusal (refusal : Refusal) :
    settle (some .nested) (some (.error refusal)) = .error refusal := rfl

theorem concrete_stop_remains_authoritative (code : Nat)
    (body : Option (Except Refusal Nat)) :
    settle (some (.concrete code)) body = .error (.request (.concrete code)) := by
  cases body with
  | none => rfl
  | some result => cases result <;> rfl

theorem stopped_stage_cannot_return_success (stop : Stop) (payload : Nat) :
    settle (some stop) (some (.ok payload)) = .error (.request stop) := by
  cases stop <;> rfl

/-- Work joins the same meter in call order. The stage's work ceiling therefore
    sees the same debit as a child that settles each debit into the owner. -/
def debitChild (meter : Nat) (work : List Nat) : Nat :=
  meter + work.sum

def debitInStage (meter : Nat) (work : List Nat) : Nat :=
  work.foldl (fun running units => running + units) meter

theorem joined_preserves_accumulated_work (work : List Nat) (meter : Nat) :
    debitInStage meter work = debitChild meter work := by
  induction work generalizing meter with
  | nil => simp [debitInStage, debitChild]
  | cons units later ih =>
    change debitInStage (meter + units) later = meter + (units + later.sum)
    rw [ih]
    simp [debitChild, Nat.add_assoc]

end CommitStageSettlement
