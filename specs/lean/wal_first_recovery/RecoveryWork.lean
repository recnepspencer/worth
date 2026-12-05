-- proof-mirror: workspaces/worth-store/crates/worth-store-recovery-runtime/src/progression/planned/basis/derivation/pending.rs:93-120 sha256:50737bb9619c28dace3ae84a68dffb02232835aa4f5ce62f5fa72cf4e65ddb02
-- proof-mirror: workspaces/worth-store/crates/worth-store-recovery-runtime/src/orchestration/recovery.rs:10-19 sha256:b384c5fa602a924bf7f92ee86148ee56a0ef7195d83b0ba1a95196c9885bc247
-- proof-mirror: workspaces/worth-store/crates/worth-store-recovery-runtime/src/orchestration/publication.rs:18-65 sha256:0e996363ad202d17178a671aa256aac1856c9debd5d403eb3ad767465206cb96
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first/successor_frames.rs:8-90 sha256:006a5f67757987b8aa6cd05d7798afb18715f6cf45893bf32ad9b968d805f114
-- proof-mirror: workspaces/worth-store/crates/worth-store-recovery-physics/src/redo_replay/plan/admission.rs:275-310 sha256:d27f44446c40dfae9d62c116d53dc962a2dd8ff6fab1d6effe7d60ed37dd88b1
import Std

namespace WalFirstRecovery

/-- A member's observed source generation and eligibility to leave its root local. -/
structure Member where
  source : Nat
  collapsible : Bool

/-- Phase checking owns a single forward cursor. An invalid member ends the scan. -/
def scan (selected source : Nat) (ordinary : Bool) : List Member → Option Nat × Nat
  | [] => (if source = selected || ordinary then some (source + 1) else none, 0)
  | member :: later =>
    if member.source = source || (member.source = source + 1 && ordinary) then
      let result := scan selected member.source (ordinary && member.collapsible) later
      (result.1, result.2 + 1)
    else (none, 1)

theorem visits_at_most_once (selected source : Nat) (ordinary : Bool) (members : List Member) :
    (scan selected source ordinary members).2 ≤ members.length := by
  induction members generalizing source ordinary with
  | nil => simp [scan]
  | cons member later ih =>
    simp only [scan, List.length_cons]
    split
    · exact Nat.succ_le_succ (ih member.source (ordinary && member.collapsible))
    · omega

def catalogWrites (terminal : Option Nat) : Nat :=
  if terminal.isSome then 1 else 0

theorem chain_settles_with_linear_visits_and_one_catalog_write
    (selected : Nat) (first : Member) (later : List Member)
    (terminal : Nat)
    (accepted : (scan selected selected true (first :: later)).1 = some terminal) :
    let outcome := scan selected selected true (first :: later)
    outcome.2 + catalogWrites outcome.1 ≤ 2 * (first :: later).length
      ∧ catalogWrites outcome.1 = 1 := by
  have bound := visits_at_most_once selected selected true (first :: later)
  simp only [accepted, catalogWrites, Option.isSome_some, ↓reduceIte, and_true]
  simp only [List.length_cons] at *
  omega

/-- The redo owner records one contiguous decision interval while planning each member. -/
def closeIntervals (start : Nat) : List Nat → List (Nat × Nat)
  | [] => []
  | width :: later => (start, start + width) :: closeIntervals (start + width) later

def decisionVisits : List (Nat × Nat) → Nat
  | [] => 0
  | (start, stop) :: later => (stop - start) + decisionVisits later

theorem member_intervals_visit_each_decision_once (start : Nat) (widths : List Nat) :
    decisionVisits (closeIntervals start widths) = widths.sum := by
  induction widths generalizing start with
  | nil => rfl
  | cons width later ih =>
    simp [closeIntervals, decisionVisits, ih]

/-- Sum the packed levels above a lone level of already-produced blocks. -/
def upperLevels (fanout : Nat) : Nat → Nat → Nat
  | 0, _ => 0
  | fuel + 1, blocks =>
    if blocks ≤ 1 then 0
    else
      let parents := (blocks + fanout - 1) / fanout
      parents + upperLevels fanout fuel parents

/-- The live root level has at most one old block, irrespective of the leaf count. -/
def pathBound (heightBelowRoot updatedKeys rootLevelBlocks upper : Nat) : Nat :=
  2 * heightBelowRoot * updatedKeys + rootLevelBlocks + upper

/-- One touched source path per key, with at most one extra block per key. -/
def lowerWrites (levels : List (Nat × Nat)) : Nat :=
  match levels with
  | [] => 0
  | (copies, extra) :: rest => copies + extra + lowerWrites rest

theorem lower_levels_fit (levels : List (Nat × Nat)) (keys : Nat)
    (perLevel : ∀ level ∈ levels, level.1 ≤ keys ∧ level.2 ≤ keys) :
    lowerWrites levels ≤ 2 * levels.length * keys := by
  induction levels with
  | nil => simp [lowerWrites]
  | cons current rest ih =>
    have currentBound := perLevel current (by simp)
    have restBound := ih (fun entry member => perLevel entry (by simp [member]))
    simp only [lowerWrites, List.length_cons, Nat.mul_succ, Nat.add_mul]
    omega

theorem successor_headroom_covers_path_writes
    (levels : List (Nat × Nat)) (keys actualRoot actualUpper rootLevelBound fanout : Nat)
    (perLevel : ∀ level ∈ levels, level.1 ≤ keys ∧ level.2 ≤ keys)
    (root : actualRoot ≤ rootLevelBound)
    (upper : actualUpper ≤ upperLevels fanout rootLevelBound rootLevelBound) :
    lowerWrites levels + actualRoot + actualUpper
      ≤ pathBound levels.length keys rootLevelBound
          (upperLevels fanout rootLevelBound rootLevelBound) := by
  have lower := lower_levels_fit levels keys perLevel
  unfold pathBound
  omega

end WalFirstRecovery
