/-
# Assumptions & Code-Path Map

The seam between a pinned read and the head that releases it. An answer that
showed a settled row relies on the row's witnesses, and on each of them where
the head has it when the answer is let go.

Assumptions:
  S1 One read right, granted by partition. Which grants reach a reader is
     `PostureSoundness`'s and `RebacReachability`'s business.
  S2 The posture is the reader's grants. A placement is no part of it, which
     is why an equal posture decides nothing about a witness.
  S3 The policy reads no relation. One that does moves the posture with every
     placement, and then every requirement is asked again.

Modeled Rust paths:
  crates/worth-authz/src/disclosure/engine.rs: Disclosure::note,
    DisclosureReads::still_allowed, DisclosureReads::witnesses_still_allowed
  crates/worth-authz/src/disclosure/basis.rs: Basis::of, Witness::at
  crates/worth-home/src/release.rs: the equal-posture shortcut

Unmodeled Rust paths: how long a fence is held against later commits
(`crates/worth-home/src/release.rs`), and the root the view itself observes,
where nothing can have moved.

Conformance: `crates/worth-authz/tests/suite/witness_release_vectors.rs`
replays `headVector` through `DisclosureReads`, and
`crates/worth-query-host/tests/suite/witnessed_rows/release_vectors.rs`
through a held answer, computed and reused, on a real home.
-/

namespace WitnessRelease

/-- One commit under the grants in force. -/
structure World where
  granted : List Nat
  place : List (Nat × Nat)
  settled : List (Nat × List Nat)

def World.reads (w : World) (scope : Nat) : Bool := w.granted.contains scope

/-- `None` once the entity is gone. -/
def World.at (w : World) (e : Nat) : Option Nat := w.place.lookup e

def World.witnesses (w : World) (r : Nat) : List Nat := (w.settled.lookup r).getD []

def World.posture (w : World) : List Nat := w.granted

/-- Whether a read of `w` at its head shows the settled row `r`. -/
def World.shows (w : World) (r : Nat) : Bool :=
  !(w.witnesses r).isEmpty &&
    (w.witnesses r).all fun e => ((w.at e).map w.reads).getD false

/-- One thing a held answer relies on. -/
inductive Requirement where
  | row (r : Nat)
  | witness (e pinned : Nat)
  deriving DecidableEq, Repr

/-- The witness list is the one the answer was read from. -/
def listed (pin _head : World) (r : Nat) : List Nat := pin.witnesses r

/-- What an answer that showed `r` noted. -/
def noted (pin head : World) (r : Nat) : List Requirement :=
  (listed pin head r).map fun e => .witness e ((pin.at e).getD 0)

/-- What an equal posture answers for: a row's own rights, no witness's. -/
def skipped : Requirement → Bool
  | .row _ => true
  | .witness _ _ => false

def stands (head : World) : Requirement → Bool
  | .row r => head.shows r
  | .witness e pinned => head.reads ((head.at e).getD pinned)

def releases (pin head : World) (r : Nat) : Bool :=
  (noted pin head r).all fun q =>
    (skipped q && pin.posture == head.posture) || stands head q

/-- An answer that showed a settled row is released exactly when the reader
may read every witness where the head places it, or where it was read once it
is gone, whatever became of the posture or of the row. -/
theorem release_rechecks_every_witness (pin head : World) (r : Nat) :
    releases pin head r = true ↔
      ∀ e ∈ pin.witnesses r, head.reads ((head.at e).getD ((pin.at e).getD 0)) = true := by
  simp [releases, noted, listed, skipped, stands]

/-! ## Conformance vector -/

/-- Witnesses 1, 2 and 3 stand in the partitions of their numbers. The reader
is granted those and partition 4, never 5. -/
def grantedScopes : List Nat := [1, 2, 3, 4]

def held : World := ⟨grantedScopes, [(1, 1), (2, 2), (3, 3)], [(9, [1, 2, 3])]⟩

/-- Each head: where it has the three witnesses (0: gone), whether the row
still stands there (1) and the partition revoked by then (0: none). -/
def headVector : List (List Nat) :=
  [[1, 2, 3, 1, 0], [1, 2, 3, 0, 0],
   [4, 2, 3, 1, 0], [1, 4, 3, 1, 0], [1, 2, 4, 1, 0],
   [5, 2, 3, 1, 0], [1, 5, 3, 1, 0], [1, 2, 5, 1, 0],
   [0, 2, 3, 0, 0], [1, 0, 3, 0, 0],
   [1, 2, 3, 1, 1], [1, 2, 3, 1, 2], [1, 2, 3, 0, 3],
   [1, 2, 3, 1, 4], [1, 4, 3, 1, 2], [1, 4, 3, 1, 4], [1, 0, 3, 0, 2]]

def headOf : List Nat → World
  | [a, b, c, stood, revoked] =>
    ⟨grantedScopes.filter (· != revoked), [(1, a), (2, b), (3, c)].filter (·.2 != 0),
      if stood = 1 then [(9, [1, 2, 3])] else []⟩
  | _ => ⟨[], [], []⟩

/-- For each head: whether the posture stands, and whether the answer is
released. -/
def verdictVector : List (List Nat) :=
  [[1, 1], [1, 1],
   [1, 1], [1, 1], [1, 1],
   [1, 0], [1, 0], [1, 0],
   [1, 1], [1, 1],
   [0, 0], [0, 0], [0, 0],
   [0, 1], [0, 1], [0, 0], [0, 0]]

theorem verdicts_conform :
    held.shows 9 = true ∧
      (headVector.map fun h =>
        [(held.posture == (headOf h).posture).toNat, (releases held (headOf h) 9).toNat]) =
      verdictVector := by
  decide

end WitnessRelease
