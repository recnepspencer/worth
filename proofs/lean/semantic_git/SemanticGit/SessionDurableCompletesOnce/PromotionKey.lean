import SemanticGit.SessionDurableCompletesOnce

/-!
# Destination promotion keys settle at most once (Inv 14)

A promotion key moves `Allocated → Settling → Settled` once, or is voided;
`PromotionSettled` refuses every record outside the fates it names
(`CustodyLedger::promoted`). A settled or voided key admits no record, so the
fate `recover_promotion` reads needs no fork and survives its discard.

proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger.rs:247-272 sha256:de8cff5d2d2eaa8eae0734288acd3f382106bc8b6af519d1c0a719a0f450a15e
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger_check.rs:141-169 sha256:c6a9e80c76d23e1719c138bf4d3a65738e3324e85792d2dbb9f7883455518440
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger_check.rs:219-244 sha256:f6c2c97cd9baa4fec47326e833f1ca0b0299231452f712e8adb0def0a0c68e54
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger_check.rs:246-318 sha256:ee83f8ad3376e51c6ac9951213bbc5aadd92d01a72aea68e57058959d50377e0
-/

namespace SemanticGit.SessionDurableCompletesOnce

/-- `HomePromotionFate`. -/
inductive Fate where
  | allocated
  | settling
  | settled (revision commit : Nat)
  | notCommitted
  deriving DecidableEq, Repr

inductive PromotionStep where
  | begin
  | land (revision commit : Nat)
  | release
  | void
  deriving DecidableEq, Repr

def Fate.isAllocated : Fate → Bool
  | .allocated => true
  | _ => false

def Fate.isSettling : Fate → Bool
  | .settling => true
  | _ => false

/-- `CustodyLedger::promoted`: `PromotionSettled` outside the named fates. -/
def Fate.accept (fate : Fate) : PromotionStep → Option Fate
  | .begin => if fate.isAllocated then some .settling else none
  | .land revision commit => if fate.isSettling then some (.settled revision commit) else none
  | .release => if fate.isSettling then some .allocated else none
  | .void => if fate.isAllocated || fate.isSettling then some .notCommitted else none

/-- `CustodyLedger::holds` for promotion records. -/
def Fate.holds (fate : Fate) : PromotionStep → Bool
  | .land revision commit => fate = .settled revision commit
  | .release => fate = .allocated
  | .void => fate = .notCommitted
  | .begin => false

def Fate.step (fate : Fate) (step : PromotionStep) : Fate := (fate.accept step).getD fate

def Fate.isFinal : Fate → Bool
  | .settled .. | .notCommitted => true
  | _ => false

/-- A settled or voided key admits no record: its fate is the one recovery
reads, with or without the fork. -/
theorem final_fate_is_kept (fate : Fate) (step : PromotionStep) (final : fate.isFinal = true) :
    fate.accept step = none := by
  cases fate <;> simp [Fate.isFinal] at final <;> cases step <;>
    simp [Fate.accept, Fate.isAllocated, Fate.isSettling]

theorem final_fate_survives_every_history (fate : Fate) (steps : List PromotionStep)
    (final : fate.isFinal = true) : steps.foldl Fate.step fate = fate := by
  induction steps with
  | nil => rfl
  | cons step rest ih =>
    simp only [List.foldl_cons, Fate.step, final_fate_is_kept fate step final, Option.getD_none]
    exact ih

def PromotionStep.isLand : PromotionStep → Bool
  | .land .. => true
  | _ => false

def promotionLandings (fate : Fate) : List PromotionStep → Nat
  | [] => 0
  | step :: rest =>
    (if step.isLand && (fate.accept step).isSome then 1 else 0) +
      promotionLandings (fate.step step) rest

/-- A destination promotion key settles at most once. -/
theorem PromotionKeySettlesAtMostOnce (fate : Fate) (steps : List PromotionStep) :
    promotionLandings fate steps ≤ (if fate.isFinal then 0 else 1) := by
  induction steps generalizing fate with
  | nil => simp [promotionLandings]
  | cons step rest ih =>
    simp only [promotionLandings]
    by_cases final : fate.isFinal = true
    · have none := final_fate_is_kept fate step final
      have same : fate.step step = fate := by simp [Fate.step, none]
      have := ih fate
      simp only [same, none, final, Option.isSome_none, Bool.and_false] at this ⊢
      simpa using this
    · by_cases lands : (step.isLand && (fate.accept step).isSome) = true
      · cases step <;> simp [PromotionStep.isLand] at lands
        rename_i revision commit
        have settling : fate.isSettling = true := by
          cases fate <;> simp_all [Fate.accept, Fate.isSettling]
        have landed : fate.step (.land revision commit) = .settled revision commit := by
          simp [Fate.step, Fate.accept, settling]
        have := ih (.settled revision commit)
        rw [landed]
        simp [Fate.isFinal] at this
        simp [PromotionStep.isLand, final, Fate.accept, settling]
        omega
      · have := ih (fate.step step)
        simp only [Bool.not_eq_true] at lands
        simp only [lands, final, Bool.false_eq_true, ite_false]
        split at this <;> omega

theorem settled_promotion_is_reachable :
    [PromotionStep.begin, .land 5 50, .void, .begin].foldl Fate.step .allocated = .settled 5 50 := by
  decide

end SemanticGit.SessionDurableCompletesOnce
