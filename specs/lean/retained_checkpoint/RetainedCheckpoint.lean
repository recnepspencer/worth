-- proof-mirror: crates/worth-relational-lineage/src/runtime/state/subsystems/lineage/naming_capture.rs:255-262 sha256:c6893ae35429f2ddc2c416bb2c5714e85eec96871d632aa529d8ae826dc03d1f
-- proof-mirror: crates/worth-relational-branch/src/history/retention/owner/retired_roots.rs:101-134 sha256:3b3cf80654e2ea357b3d97c9e4f45a51effcd4378b5d940642fa10e8f109a02a
-- proof-mirror: crates/worth-relational-lineage/src/runtime/state/subsystems/lineage/pinned_naming_basis.rs:25-57 sha256:ab59cd2c8e03bf57eb45f3cc5d168403ac2e51b893e27925ffea4d4d858cbe40
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger/checkpoint/review.rs:111-113 sha256:71bd9ba0c9f7e917374ba024e54803e2a0b3850358a4cd458ebf8fba2ba964f3
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/catalog/checkpoint.rs:54-67 sha256:d19a39943e9258761f902e08473c74f147c1666862e4151cb8728e004858bbef
-- proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table_capture.rs:86-104 sha256:747bec2ea629f9d8c62b06ba0097804fb50acd4f1e5c3ec8b2ba492b2a80b9c5
-- proof-mirror: crates/worth-relational-lineage/src/lineage/groups/historical_fork.rs:81-87 sha256:dda2e30cf358e47e3e8351e1a077a083f9710a277d7fc14649df6a0c96001582
-- proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table.rs:85-91 sha256:3b4fff1df1b7e236b28bf3f6731e8db00851fa94f85e505a99b300e1a87d0d7d
import Std

namespace RetainedCheckpoint

inductive ReviewPhase
  | open | sealed | proposed | settling | settled | cancelled
  deriving DecidableEq

structure Review where
  phase : ReviewPhase
  imported : Bool
  branchRetired : Bool

def retainReview (r : Review) : Bool :=
  r.phase != .cancelled || r.imported || !r.branchRetired

def compactReview (r : Option Review) : Option Review :=
  r.filter retainReview

theorem liveReviewKept (review : Review) (live : review.phase ≠ .cancelled) :
    compactReview (some review) = some review := by
  simp [compactReview, Option.filter, retainReview, live]

theorem importedReceiptKept (review : Review) (imported : review.imported = true) :
    compactReview (some review) = some review := by
  simp [compactReview, Option.filter, retainReview, imported]

theorem retiredCancelledReviewReclaimed (review : Review)
    (cancelled : review.phase = .cancelled) (localReview : review.imported = false)
    (retired : review.branchRetired = true) :
    compactReview (some review) = none := by
  simp [compactReview, Option.filter, retainReview, cancelled, localReview, retired]

theorem visibleReviewAgreesAfterTail (review : Review) (after : Option Review)
    (live : review.phase ≠ .cancelled) :
    (after.or (compactReview (some review))) = (after.or (some review)) := by
  rw [liveReviewKept review live]

-- A prior value is visible on the half-open interval ending at its replacement.
def visible (written replacement basis : Nat) : Bool :=
  decide (written ≤ basis ∧ basis < replacement)

def keepReplacement (written replacement : Nat) (positions : List Nat) : Bool :=
  positions.any (visible written replacement)

theorem admissibleReadUnchanged (written replacement basis : Nat)
    (positions : List Nat) (admitted : basis ∈ positions) :
    (keepReplacement written replacement positions && visible written replacement basis)
      = visible written replacement basis := by
  cases same : visible written replacement basis
  · simp
  · have kept : keepReplacement written replacement positions = true := by
      exact List.any_eq_true.mpr ⟨basis, admitted, same⟩
    simp [kept]

theorem unselectedIntervalReclaimed (written replacement : Nat)
    (positions : List Nat)
    (absent : ∀ basis ∈ positions, visible written replacement basis = false) :
    keepReplacement written replacement positions = false := by
  cases kept : keepReplacement written replacement positions
  · rfl
  · obtain ⟨basis, selected, seen⟩ := List.any_eq_true.mp kept
    rw [absent basis selected] at seen
    cases seen

-- An admitted pin already owns a root. Compaction rewrites the serving root.
def compactRoots (pinned serving : Option Nat) (keep : Bool) :
    Option Nat × Option Nat :=
  (pinned, serving.filter (fun _ => keep))

theorem pinnedRootUnchanged (pinned serving : Option Nat) (keep : Bool) :
    (compactRoots pinned serving keep).1 = pinned := rfl

end RetainedCheckpoint
