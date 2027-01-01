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

The same projection covers producer output and authored rows.
`FieldWrites::insert_witnessed` in crates/worth-relational/src/commit/witnessed.rs
includes the action subject. `Facts::witnesses` in crates/worth-relational/src/constraints/authority.rs
reads the canonical list in both cases. `PinnedCore::open_blob` in
crates/worth-query-host/src/session/blobs.rs calls `with_row` before opening
bytes. The row gate is `WitnessProjection.witness_conjunction`. The visibility
premise of `WitnessRelease.twin_worlds_agree` applies to the same conjunction.
The latter theorem models paths, not blob custody, authoring or merge.
The public row and blob twins in
crates/worth-query-open/tests/suite/witnessed_rows/authored.rs exercise this
composition. The first-witness-only mutant checks the common read gate.

The worker tests below also exercise the conjunction at dispatch and
after changes to either witness. In crates/worth-query-host/src/write/answer.rs
`Draft::record_question` retains direct and child reads. In
crates/worth-query-host/src/write/answer/evidence.rs
`DraftCore::asked_inputs` uses them to locate selected attachments, leaving
both audiences to `Tx::effect_input` in crates/worth-relational/src/commit/blobs.rs.
Source selection, custody and the worker lease protocol are outside this model.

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
`crates/worth-query-open/tests/suite/witnessed_rows/release_vectors.rs`
through a held answer, computed and reused, on a real home.

Rust witnesses:
  crates/worth-query-open/tests/suite/witnessed_rows/authored.rs::supplier_data_changes_only_the_joint_readers_row_and_blob
  crates/worth-authz/tests/suite/witness_release_vectors.rs::a_recorded_read_is_released_exactly_where_lean_releases_it
  crates/worth-query-open/tests/suite/witnessed_rows/release_vectors.rs::a_reused_answer_is_released_exactly_where_lean_releases_it
  crates/worth-query-open/tests/suite/witnessed_rows/release_vectors.rs::an_answer_in_hand_is_released_exactly_where_lean_releases_it
  crates/worth-authz/tests/suite/witnessed_rows.rs::a_row_of_three_witnesses_is_seen_by_readers_of_all_three
  crates/worth-home/tests/suite/formal_vectors.rs::only_readers_of_every_witness_observe_a_birth_and_wake
  crates/worth-query-open/tests/suite/witnessed_rows/paths/changes.rs::every_lean_coverage_case_is_disclosed_even_without_hits
  crates/worth-relational/tests/suite/released_reads.rs::only_a_released_field_can_feed_a_witnessed_path
  crates/worth-jobs/tests/suite/input_blobs/witnessed.rs::both_witnesses_release_exact_bytes_and_admit_the_answer
  crates/worth-jobs/tests/suite/input_blobs/witnessed.rs::requester_missing_either_witness_sees_an_absent_file
  crates/worth-jobs/tests/suite/input_blobs/witnessed.rs::worker_missing_either_witness_leaves_no_job_or_effect
  crates/worth-jobs/tests/suite/input_blobs/witnessed.rs::losing_either_witness_before_issue_refuses_delivery_for_both_parties
  crates/worth-jobs/tests/suite/input_blobs/witnessed.rs::either_party_losing_a_witness_after_issue_ends_the_lease_like_an_edit
  crates/worth-jobs/tests/suite/input_blobs/witnessed.rs::deleting_or_moving_either_witness_ends_the_lease_like_an_edit
  crates/worth-jobs/tests/suite/input_blobs/witnessed.rs::neither_an_unread_row_nor_its_label_can_supply_bytes
  crates/worth-jobs/tests/suite/input_blobs/witnessed.rs::explicit_reference_cannot_supply_a_hidden_or_absent_file
  crates/worth-jobs/tests/suite/input_blobs/witnessed.rs::a_parent_can_transfer_a_file_read_only_by_its_child
  crates/worth-jobs/tests/suite/input_blobs/witnessed.rs::identical_bytes_prefer_the_ordinary_source
  crates/worth-jobs/tests/suite/input_blobs/witnessed.rs::a_query_projection_alone_cannot_supply_a_witnessed_blob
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

/-
Assumptions & Code-Path Map
A candidate is one ordered trail produced by crates/worth-query-settle/src/produce/paths/walk.rs, including
its substituted containers. Each visible step can consult its own released
link. A stand-in retains only the released value. The callback is deterministic.
The input list has one item per discovered path, before disclosure. Waiting
blocks publication (crates/worth-relational/src/schema/producer_reads/mod.rs). A refused ancestor is
propagated to all declared descendants. crates/worth-query-host/src/read/settled.rs selects the partition
before testing for hits. crates/worth-query-host/src/live/settled.rs compares the disclosed results.
-/
namespace Paths

inductive Status where
  | decided | refused | ancestor | waiting
  deriving DecidableEq, BEq, Repr

def publish (blocked : Bool) (s : Status) : Option Status :=
  if s = .waiting then none else if blocked then some .ancestor else some s

def coverage (hits : Nat) (blocked : Bool) (s : Status) : List Status :=
  let _ := hits
  match publish blocked s with
  | some .refused => [.refused]
  | some .ancestor => [.ancestor]
  | _ => []

theorem coverage_is_complete (hits : Nat) (blocked : Bool) (s : Status) :
    coverage hits blocked s =
      (if s = .waiting then [] else if blocked then [.ancestor]
       else if s = .decided then [] else [s]) ∧
    (publish blocked s = none ↔ s = .waiting) := by
  cases s <;> cases blocked <;> simp [coverage, publish]

structure Path where
  key : Nat
  witnesses : List Nat
  standIn : Option Nat
  box : Nat
  recipe : Nat
  blocked : Bool
  status : Status
  deriving DecidableEq

def visible (read : Nat → Bool) (p : Path) : Bool :=
  p.witnesses.all read && p.standIn.all read

def released (p : Path) : Path := {p with recipe := 0}

def result (p : Path) : Nat × Option Nat × List Status :=
  let hit := if publish p.blocked p.status = some .decided then some p.box else none
  (p.key, hit, coverage 0 p.blocked p.status)

def settle (ps : List Path) := ps.map fun p => (p, result p)

def disclose (read : Nat → Bool) (ps : List Path) :=
  ((settle ps).filter fun row => visible read row.1).map Prod.snd

def inputs (read : Nat → Bool) (ps : List Path) :=
  (ps.filter fun p => p.witnesses.all read && p.standIn.all read).map released

theorem settle_commutes_with_visibility (read : Nat → Bool) (ps : List Path) :
    disclose read ps = (inputs read ps).map result := by
  induction ps with
  | nil => rfl
  | cons p ps ih =>
    unfold disclose settle inputs at *
    simp only [List.map_cons, List.filter_cons, visible]
    split <;> simp_all [released, result, visible]

def observe (budget : Nat) (read : Nat → Bool) (before ps : List Path) :=
  if ps.length ≤ budget then
    some (disclose read ps, decide (disclose read before ≠ disclose read ps))
  else none

theorem twin_worlds_agree (budget : Nat) (read : Nat → Bool) (before a b : List Path)
    (left : a.length ≤ budget) (right : b.length ≤ budget)
    (same : inputs read a = inputs read b) :
    observe budget read before a = observe budget read before b := by
  simp only [observe, left, right, ite_true, settle_commutes_with_visibility, same]

def pathVector : List (List Nat) :=
  [[0, 0, 1, 1], [0, 1, 0, 1], [1, 1, 0, 1], [0, 0, 0, 0]]

theorem path_vectors_conform :
    pathVector.all (fun v =>
      (coverage v[0]! (v[1]! == 1) (if v[2]! == 1 then .refused else .decided)).length == v[3]!) = true := by
  decide

def visibilityVector : List Nat := [0, 0, 0, 0, 0, 0, 0, 1]

def substituted : Path := ⟨1, [0, 1], some 2, 9, 8, false, .decided⟩

def projectionVector : List Nat := [1, 0]

theorem visible_vectors_conform :
    ((List.range 8).map fun bits =>
      (visible (fun scope => bits.testBit scope) substituted).toNat) = visibilityVector ∧
    [((released substituted).box == substituted.box).toNat,
     ((released substituted).recipe == substituted.recipe).toNat] = projectionVector := by
  decide

end Paths
