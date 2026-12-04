-- proof-mirror: crates/worth-runtime-world/src/history/catalog/merge_reach.rs:37-66 sha256:2a6c132a3130172e7f18b4a339f54955390aea5ca1c3ed12a40870b99e1c8c6e
import Std

namespace MergeReachability

inductive History
  | root (label : Nat)
  | ordinary (label : Nat) (parent : History)
  | merged (label : Nat) (parent alternate : History)

def reaches (source : Nat) : History → Bool
  | .root label => source == label
  | .ordinary label parent => source == label || reaches source parent
  | .merged label parent alternate =>
    source == label || reaches source parent || reaches source alternate

-- A run ends at its first merge. Its ordinary rows can only match by
-- identity. When none matches, the two recorded parents are the entire
-- remaining search frontier.
def scanRun (source : Nat) : History → Bool × Option (History × History)
  | .root label => (source == label, none)
  | .ordinary label parent =>
    if source == label then (true, none) else scanRun source parent
  | .merged label parent alternate =>
    if source == label then (true, none) else (false, some (parent, alternate))

def finish (source : Nat) (result : Bool × Option (History × History)) : Bool :=
  result.1 || match result.2 with
  | none => false
  | some (parent, alternate) => reaches source parent || reaches source alternate

theorem run_preserves_reachability (source : Nat) (head : History) :
    finish source (scanRun source head) = reaches source head := by
  induction head with
  | root label => simp [finish, reaches, scanRun]
  | ordinary label parent ih =>
    by_cases h : (source == label) = true
    · simp [h, scanRun, reaches, finish]
    · simpa [h, scanRun, reaches] using ih
  | merged label parent alternate parentIH alternateIH =>
    by_cases h : source == label <;> simp [h, scanRun, reaches, finish]

-- Recorded generations decrease along both edges. If the split's generation
-- is at or behind a source that the run did not match, neither parent can
-- still contain the source.
theorem cutoff_below_both_parents (source split parent alternate : Nat)
    (tooOld : split ≤ source) (first : parent < split) (second : alternate < split) :
    parent < source ∧ alternate < source := by omega

end MergeReachability
