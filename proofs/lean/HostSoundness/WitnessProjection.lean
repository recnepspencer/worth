/-
# Assumptions & Code-Path Map

Who sees a row settled from others, on `PostureSoundness`'s authorizer.

Assumptions:
  B1 A witness is an authored row, so `decision` judges it as it judges any
     row. A settled row settled from another lists that row's authored
     witnesses (`crates/worth-relational/src/commit/emissions/witnessed.rs`).
  B2 The witness list of a settled row never changes under one id: other
     witnesses make another row (`crates/worth-relational/src/constraints/witnessed.rs`).
  B3 `decision` stands for one read right. Production intersects a set of
     them, each alone as here (`Rights::intersect`).
  B4 A commit's writes are listed by what they do to the rows disclosure
     reads. `movesRelation` is `moves_relation` over them.

The same projection covers producer output and authored rows.
`FieldWrites::insert_witnessed` in crates/worth-relational/src/commit/witnessed.rs
includes the action subject. `Facts::witnesses` in crates/worth-relational/src/constraints/authority.rs
reads the canonical list in both cases. `PinnedSnapshot::open_blob` in
crates/worth-query-host/src/session/blobs.rs calls `with_row` before opening
bytes. The row gate is `WitnessProjection.witness_conjunction`. The visibility
premise of `WitnessRelease.twin_worlds_agree` applies to the same conjunction.
The latter theorem models paths, not blob custody, authoring or merge.
The public row and blob twins in
crates/worth-query-host/tests/suite/witnessed_rows/authored.rs exercise this
composition. The first-witness-only mutant checks the common read gate.

Modeled Rust paths:
  crates/worth-authz/src/disclosure/basis.rs: Basis::of, Basis::rights,
    Witness::at
  crates/worth-authz/src/disclosure/engine.rs: Disclosure::note,
    DisclosureReads::still_allowed
  crates/worth-relational/src/commit/relation.rs: moves_relation,
    relation_epoch

Unmodeled Rust paths: field policies on the settled row, and what an answer
kept for later stores (`crates/worth-query-host/src/memo/stored.rs`).

Conformance: the release rule is replayed from
`proofs/lean/composition/witnessed_settlement`. The epoch rule is replayed by
`crates/worth-home/tests/suite/witnessed_rows/held_reads.rs` on a real home.

Rust witnesses:
  crates/worth-query-host/tests/suite/witnessed_rows/authored.rs::supplier_data_changes_only_the_joint_readers_row_and_blob
  crates/worth-home/tests/suite/witnessed_rows/held_reads.rs::settling_rows_nobody_told_of_moves_no_readers_authority
-/

import PostureSoundness

namespace WitnessProjection

open PostureSoundness

/-- What one commit holds: the edges disclosure reads, where each entity is
placed, and the witnesses each settled row was settled from. -/
structure Rows where
  data : Data
  place : Nat → Option Nat
  witnesses : Nat → List Nat

/-- One side of a pinned read: a commit under the authority in force. -/
structure Side where
  auth : Auth
  now : Nat
  rows : Rows

/-- The reader: a policy, a principal and a branch. -/
structure Reader where
  policy : Policy
  principal : Nat
  branch : Nat

open Classical in
noncomputable def reads (R : Reader) (s : Side) (e k : Nat) : Bool :=
  decide (decision R.policy s.auth s.rows.data R.principal R.branch ⟨e, k⟩ s.now = .allowed)

/-- Where the head is asked about a witness (`Witness::at`): its placement
there, or the one it was read in once it is gone. -/
def asked (head : Side) (e pinned : Nat) : Nat := (head.rows.place e).getD pinned

/-- One witness, on both sides (`Witness::rights`). -/
noncomputable def witnessSeen (R : Reader) (pin head : Side) (e : Nat) : Bool :=
  match pin.rows.place e with
  | none => false
  | some k => reads R pin e k && reads R head e (asked head e k)

/-- The rights shared so far, as `Basis::rights` folds them: `none` before
the first witness, and no further witness once nothing is shared. -/
noncomputable def shared (R : Reader) (pin head : Side) : Option Bool → List Nat → Bool
  | acc, [] => acc.getD false
  | acc, e :: rest =>
    let held := acc.getD true && witnessSeen R pin head e
    if held then shared R pin head (some held) rest else false

/-- Whether the settled row `r` is disclosed. -/
noncomputable def visible (R : Reader) (pin head : Side) (r : Nat) : Bool :=
  shared R pin head none (pin.rows.witnesses r)

/-- What a held answer that showed `r` relies on: each witness, with the
partition it was read in. -/
def noted (pin : Side) (r : Nat) : List (Nat × Nat) :=
  (pin.rows.witnesses r).filterMap fun e => (pin.rows.place e).map fun k => (e, k)

noncomputable def released (R : Reader) (pin head : Side) (r : Nat) : Bool :=
  (noted pin r).all fun q => reads R head q.1 (asked head q.1 q.2)

theorem shared_some (R : Reader) (pin head : Side) (ws : List Nat) :
    shared R pin head (some true) ws = true ↔ ∀ e ∈ ws, witnessSeen R pin head e = true := by
  induction ws with
  | nil => simp [shared]
  | cons e rest ih =>
    cases h : witnessSeen R pin head e <;> simp [shared, h, ih]

theorem witnessSeen_iff (R : Reader) (pin head : Side) (e : Nat) :
    witnessSeen R pin head e = true ↔
      ∃ k, pin.rows.place e = some k ∧ reads R pin e k = true ∧
        reads R head e ((head.rows.place e).getD k) = true := by
  unfold witnessSeen asked
  cases pin.rows.place e <;> simp

/-- A settled row is disclosed exactly when it has a witness and the reader
may read every one, at the pin where the pin places it and at the head where
the head places it. -/
theorem witness_conjunction (R : Reader) (pin head : Side) (r : Nat) :
    visible R pin head r = true ↔
      pin.rows.witnesses r ≠ [] ∧ ∀ e ∈ pin.rows.witnesses r, ∃ k,
        pin.rows.place e = some k ∧ reads R pin e k = true ∧
          reads R head e ((head.rows.place e).getD k) = true := by
  simp only [← witnessSeen_iff]
  unfold visible
  cases pin.rows.witnesses r with
  | nil => simp [shared]
  | cons e rest =>
    cases h : witnessSeen R pin head e <;> simp [shared, h, shared_some]

/-! ## Commits that settle and retract -/

/-- One write of a commit, as far as disclosure reads it. -/
inductive Write where
  | settle (r : Nat) (witnesses : List Nat)
  | retract (r : Nat)
  | move (e k : Nat)
  | file (e parent : Nat)

/-- The partition every settled row stands in, which takes no grant. -/
def reserved : Nat := 18446744073709551615

def Rows.write (c : Rows) : Write → Rows
  | .settle r ws =>
    { c with place := fun e => if e = r then some reserved else c.place e
             witnesses := fun x => if x = r then ws else c.witnesses x }
  | .retract r =>
    { c with place := fun e => if e = r then none else c.place e
             witnesses := fun x => if x = r then [] else c.witnesses x }
  | .move e k => { c with place := fun x => if x = e then some k else c.place x }
  | .file e p =>
    { c with data := { c.data with
        filedIn := fun x => if x = e then p :: c.data.filedIn x else c.data.filedIn x } }

def Rows.commit (c : Rows) (ws : List Write) : Rows := ws.foldl Rows.write c

/-- The records a witnessed row is born and retracted with decide nothing
about any other row, so they move no relation epoch. -/
def movesRelation : Write → Bool
  | .settle _ _ => false
  | .retract _ => false
  | .move _ _ => true
  | .file _ _ => true

/-- `relation_epoch`: the parent's, unless a write moved a relation. -/
def epochAfter (ws : List Write) (parent commit : Nat) : Nat :=
  if ws.any movesRelation then commit else parent

/-- Retracting a row at the head neither hides it from a pin that holds it
nor blocks the release of an answer that showed it. -/
theorem retracted_row_releases (R : Reader) (pin head : Side) (r x : Nat)
    (authored : x ∉ pin.rows.witnesses r) :
    let after := { head with rows := head.rows.write (.retract x) }
    visible R pin after r = visible R pin head r ∧
      (visible R pin head r = true → released R pin after r = true) := by
  intro after
  have same : ∀ e ∈ pin.rows.witnesses r,
      witnessSeen R pin after e = witnessSeen R pin head e := by
    intro e he
    have ne : e ≠ x := fun eq => authored (eq ▸ he)
    simp only [witnessSeen, asked, reads, after, Rows.write, ne, ite_false]
    cases pin.rows.place e <;> rfl
  have alike : visible R pin after r = visible R pin head r := by
    apply Bool.eq_iff_iff.mpr
    simp only [witness_conjunction, ← witnessSeen_iff]
    constructor
    · rintro ⟨some_, all⟩
      exact ⟨some_, fun e he => same e he ▸ all e he⟩
    · rintro ⟨some_, all⟩
      exact ⟨some_, fun e he => (same e he).symm ▸ all e he⟩
  refine ⟨alike, fun shown => ?_⟩
  rw [← alike, witness_conjunction] at shown
  simp only [released, noted, List.all_eq_true, List.mem_filterMap]
  rintro ⟨e, k⟩ ⟨e', he, placed⟩
  obtain ⟨k', at_, _, there⟩ := shown.2 e' he
  simp only [at_, Option.map_some, Option.some.injEq, Prod.mk.injEq] at placed
  obtain ⟨rfl, rfl⟩ := placed
  exact there

/-- A commit that only settles and retracts rows keeps every reader's
posture, and leaves what the posture answers for as it was: the edges, and
the placement of every entity it did not settle or retract. -/
theorem witness_birth_keeps_posture (pol : Policy) (A : Auth) (P B now : Nat)
    (c : Rows) (ws : List Write) (parent commit : Nat)
    (settles : ∀ w ∈ ws, (∃ r vs, w = .settle r vs) ∨ ∃ r, w = .retract r) :
    posture pol A P B now (epochAfter ws parent commit) = posture pol A P B now parent ∧
      (c.commit ws).data = c.data ∧
      ∀ e, (∀ w ∈ ws, (∀ vs, w ≠ .settle e vs) ∧ w ≠ .retract e) →
        (c.commit ws).place e = c.place e := by
  refine ⟨?_, ?_⟩
  · have still : ws.any movesRelation = false := by
      rw [List.any_eq_false]
      intro w hw
      rcases settles w hw with ⟨r, vs, rfl⟩ | ⟨r, rfl⟩ <;> simp [movesRelation]
    simp [epochAfter, still]
  · induction ws generalizing c with
    | nil => exact ⟨rfl, fun _ _ => rfl⟩
    | cons w rest ih =>
      have ih := ih (c.write w) (fun v hv => settles v (List.mem_cons_of_mem _ hv))
      rcases settles w (List.mem_cons_self ..) with ⟨r, vs, rfl⟩ | ⟨r, rfl⟩
      · refine ⟨ih.1, fun e other => ?_⟩
        have ne : e ≠ r := fun eq => (other _ (List.mem_cons_self ..)).1 vs (eq ▸ rfl)
        refine (ih.2 e fun v hv => other v (List.mem_cons_of_mem _ hv)).trans ?_
        simp [Rows.write, ne]
      · refine ⟨ih.1, fun e other => ?_⟩
        have ne : e ≠ r := fun eq => (other _ (List.mem_cons_self ..)).2 (eq ▸ rfl)
        refine (ih.2 e fun v hv => other v (List.mem_cons_of_mem _ hv)).trans ?_
        simp [Rows.write, ne]

/-- A commit that moves a placement or files an edge is its own epoch, even
when it settles rows as well: the exemption covers nothing else. -/
theorem other_moves_keep_moving_the_epoch (ws : List Write) (parent commit : Nat)
    (moves : ∃ w ∈ ws, (∃ e k, w = .move e k) ∨ ∃ e p, w = .file e p) :
    epochAfter ws parent commit = commit := by
  obtain ⟨w, hw, kind⟩ := moves
  have some_ : ws.any movesRelation = true := by
    rw [List.any_eq_true]
    exact ⟨w, hw, by rcases kind with ⟨e, k, rfl⟩ | ⟨e, p, rfl⟩ <;> rfl⟩
  simp [epochAfter, some_]

/-! ## Both answers are reachable -/

/-- Alice reads partition 9 and nothing else. -/
def aliceReader : Reader := ⟨plain, 0, 1⟩

def pairOf (first second : Nat) : Rows :=
  ⟨noEdges, fun e => if e = 5 then some first else if e = 6 then some second else none,
    fun r => if r = 7 then [5, 6] else []⟩

def aliceSide (rows : Rows) : Side :=
  ⟨{ aliceHome with grants := fun i t => if i = 1 ∧ t = .scope 9 then some aliceReads else none },
    0, rows⟩

theorem alice_reads_nine (rows : Rows) (e k : Nat) (plainRows : rows.data = noEdges) :
    reads aliceReader (aliceSide rows) e k = true ↔ k = 9 := by
  have denied : ¬ Applies plain (aliceSide rows).auth noEdges 0 1 ⟨e, k⟩ 0 false := by
    rintro ⟨i, t, h, hg, allow, -⟩
    simp only [aliceSide] at hg
    split at hg
    · cases hg; cases allow
    · cases hg
  have applies : Applies plain (aliceSide rows).auth noEdges 0 1 ⟨e, k⟩ 0 true ↔ k = 9 := by
    constructor
    · rintro ⟨i, t, h, hg, -, -, -, -, cover, -⟩
      simp only [aliceSide] at hg
      split at hg
      · rename_i at_; rw [at_.2] at cover; exact cover.symm
      · cases hg
    · rintro rfl
      refine ⟨1, .scope 9, aliceReads, by simp [aliceSide], rfl, .self, rfl, ?_, rfl, fun _ => ?_⟩
      · exact ⟨fun _ e => (by cases e), fun _ e => (by cases e)⟩
      · intro x hx; cases hx
  constructor
  · intro seen
    apply Classical.byContradiction
    intro other
    rw [reads, decide_eq_true_iff] at seen
    have none_ : ¬ Applies plain (aliceSide rows).auth rows.data 0 1 ⟨e, k⟩ 0 true := by
      rw [plainRows]; exact fun a => other (applies.mp a)
    have hidden := decision_withheld (plainRows ▸ denied) (by rfl) none_
    exact Decision.noConfusion (seen.symm.trans hidden)
  · intro nine
    rw [reads, decide_eq_true_iff]
    exact decision_allowed (plainRows ▸ denied) (by simp [aliceReader, plain])
      (plainRows ▸ applies.mpr nine)

/-- The row both of whose witnesses Alice reads is shown, and is hidden once
the head has moved one of them where she does not. -/
theorem a_moved_witness_hides_the_row :
    visible aliceReader (aliceSide (pairOf 9 9)) (aliceSide (pairOf 9 9)) 7 = true ∧
      visible aliceReader (aliceSide (pairOf 9 9)) (aliceSide (pairOf 9 8)) 7 = false := by
  constructor
  · rw [witness_conjunction]
    simp [aliceSide, pairOf]
    exact ⟨(alice_reads_nine (pairOf 9 9) 5 9 rfl).mpr rfl,
      (alice_reads_nine (pairOf 9 9) 6 9 rfl).mpr rfl⟩
  · apply Bool.eq_false_iff.mpr
    rw [Ne, witness_conjunction]
    rintro ⟨-, all⟩
    obtain ⟨k, -, -, there⟩ := all 6 (by simp [aliceSide, pairOf])
    have := (alice_reads_nine (pairOf 9 8) 6 _ rfl).mp there
    simp [aliceSide, pairOf] at this

end WitnessProjection
