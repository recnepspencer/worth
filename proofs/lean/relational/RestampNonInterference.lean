/- Assumptions & Code-Path Map
System guarantee: landing a branch tells its author nothing about rows they
cannot read, and still charges them for everything they change. A landing is
a merge of one branch into another or the adoption of a gesture.
* `target_only_restamp_preserves_value_and_clock`: in every reachable home, a
  row only the target created keeps its cell when a landing rewrites it,
  takes the landing's clock, and stays Lamport-sound along ancestry. It is a
  restamped key and not a written one.
* `restamp_exclusion_s8_noninterference`: two targets that agree on every key
  the author can read or the landing touches give one verdict and one set of
  denied keys at both doors, when restamps are not charged.
* `hidden_history_noninterference`: the same between two whole histories that
  differ only in what others wrote to rows the author cannot read, however
  those writes interleave with commits, forks and landings.
* `authored_writes_remain_confined`: a key whose cell differs from the
  target's, or that the source changed, both sides disputed or a note wrote,
  is charged; so an admitted landing changes only rows its author may write.
* `conflicts_told_only_to_cleared`: an author hears that conflicts remain
  only when a merge would admit them, or when they read every row an
  adoption charges.
* `charging_restamp_leaks_hidden_rows` refutes charging restamps: one hidden
  row turns an admitted landing into a refusal that counts it.

Assumptions:
  R1 A landing charges its author for the written keys and for no restamped
     key, whatever kind of row it is. `MergeInputs::landing_keys` in
     crates/worth-home/src/merge_touches.rs splits the two for both doors:
     `merge_branch` in crates/worth-home/src/merging.rs hands the restamped
     rows to the seal as `MergeSeal::Branch`, `adopt_gesture` in
     crates/worth-home/src/replay.rs as `MergeSeal::Direct`. The log keeps
     the split as `LoggedWrite.restamped`
     (crates/worth-relational/src/rows/codec/wire.rs), so `rewind_touches` in
     crates/worth-home/src/rewind.rs charges an undo or a redo no restamp
     either. Before #1285 a merge exempted only edges and live relation names
     and an adoption nothing. Killed by the mutants that exempt nothing at
     either door.
  R2 Every key the source changed since the base is charged, even when its
     cell ends equal to the target's (`source_keys` in
     crates/worth-home/src/merge_inputs.rs). Killed by the mutant that
     charges only changed cells.
  R3 A resolution decides only a key both sides changed (`MergeSides::resolve`
     in crates/worth-relational/src/git/decision.rs), so R2 charges it
     (`disputed_touched`). Killed by the mutant that applies a resolution to
     a row nobody disputes.
  R4 A key a note wrote is charged, even at the value it had (`note_landing`
     in crates/worth-home/src/merge_touches.rs takes it off the restamped
     rows). Killed by the mutant that leaves it out.
  R5 A restamped key is exempt only while its landed cell equals the
     target's (`landing_keys`; `unchanged_keys` in
     crates/worth-relational/src/commit/seal.rs). With R2 and R4 in force no
     other key can change (`written_eq_touched`), so this check is the second
     guard on a note's writes. Killed by the mutant that drops both guards.
  R6 A merged key keeps the target's atom only as FieldMerge's `keepTarget`
     says, and a rewrite carries the landing's clock: a merge's above both
     heads and the base, an adoption's the parent's next (`next_clock` in
     crates/worth-relational/src/commit/root.rs; FieldMerge.lean and
     FieldMergeClock.lean map the other enforcing paths). Killed by the
     mutants that clock a merge from the target alone, that leave an
     adoption at its parent's clock and that write the source's cell.
  R7 Adoption takes no resolutions and refuses on any conflict
     (`adopt_gesture`). Killed by the mutant that resolves at that door.
  R8 Conflicts are told after admission: `admit_before_conflicts` in
     crates/worth-home/src/merge_gate.rs admits the author to the whole merge
     first, and `adopt_gesture` first reads every charged row for them
     (`read_source` in crates/worth-home/src/source_read.rs). Killed by the
     mutants that tell either door's conflicts to anyone.
  R9 What an author may read and write is an arbitrary function of the key,
     fixed while one landing is judged. Environment assumption; a hidden key
     the source itself changed is charged by R2, so the histories compared
     here require the source to leave hidden keys alone.
  Reachability: `restamp_noninterference_vector` evaluates single keys by
  `decide` at both doors: target-only, source-only, agreeing, conflicting,
  resolved, noted and deleted ones; `charging_restamp_leaks_hidden_rows` is a
  pair of runs from the initial home.

Modeled Rust paths: crates/worth-home/src/merge_touches.rs (`landing_keys`,
  `note_landing`), crates/worth-home/src/merging.rs (`merge_branch`: plan,
  admission, note and the readmission of keys that stopped being restamps),
  crates/worth-home/src/replay.rs (`adopt_gesture`),
  crates/worth-home/src/merge_inputs.rs (base, sides and `source_keys`),
  crates/worth-relational/src/commit/seal.rs (`unchanged_keys`).

Unmodeled Rust paths: merges that land no commit of their own, up to date or by
  fast-forward (`merge_branch` in crates/worth-home/src/merging.rs, which
  admits the author before either), which grants give an audience its keys,
  protections, approvals and merge evidence, automatic cleanup keys
  (`authority_keys`), derived rows beyond the ones a note stands for, relation
  and name rows' own merge laws with the split choices `Tx::decided` charges
  (TypedSplit.lean, PersistentNaming.lean), the replay of an undone merge
  (`restamp_again` in crates/worth-home/src/merge_touches.rs), the retirement
  of an adopted gesture's branch (see GestureAndWorkIsolation in
  proofs/lean/HostSoundness), and the clock value itself as a channel.

Conformance: `restampVector` lists single-key landings with what each must
  charge, store and answer. crates/worth-home/tests/suite/restamp_vectors.rs
  replays each against `Home::merge_branch` and `Home::adopt_gesture` for
  three authors, and charges an undo and a redo of each landing to all three.
  The last column, what an overcharging door would answer, is the model's
  alone.

Rust witnesses:
  crates/worth-home/tests/suite/restamp_vectors.rs::every_landing_stores_and_charges_what_the_lean_model_records
-/

import FieldMergeClock

/-!
Why a landing must not charge its author for rows it only restamps.

`Landing` is one three-way landing over FieldMerge's atoms: base, target and
source rows, resolutions and a note. `landed` is the row table it stores,
by FieldMerge's `mergedAtom`. What the author answers for is `charged`, whose
treatment of restamped keys is a parameter (`Exemption`), so the sound rule
and an overcharging one run on the same machine. `run` composes commits,
forks and landings from FieldMergeClock's initial home.
-/

namespace RestampNonInterference

open FieldMerge FieldMergeClock

/-- The two ways a branch lands. -/
inductive Door where
  | merge
  | adopt
  deriving DecidableEq, Repr

/-- What one principal may read and write, by key. -/
structure Audience where
  mayRead : Nat → Bool
  mayWrite : Nat → Bool

/-- One three-way landing: the rows of its base, target and source, the
author's resolutions, and what a note or derived output writes after it. -/
structure Landing where
  base : Nat → Option Atom
  target : Nat → Option Atom
  source : Nat → Option Atom
  res : Resolutions
  note : List (Nat × Cell)

/-- The resolution in force: adoption takes none. -/
def sideOf (door : Door) (m : Landing) (k : Nat) : Option Side :=
  match door with
  | .merge => m.res k
  | .adopt => none

/-- What the note writes at `k`. -/
def noted (m : Landing) (k : Nat) : Option Cell := FieldMergeClock.written m.note k

/-- The atom the landing stores at `k`, at clock `σ`. -/
def landed (door : Door) (σ : Nat) (m : Landing) (k : Nat) : Option Atom :=
  match noted m k with
  | some c => store c σ
  | none => mergedAtom keepTarget σ (resolvedLaw (sideOf door m k)) (m.base k) (m.target k) (m.source k)

def sourceTouched (m : Landing) (k : Nat) : Bool := decide (m.base k ≠ m.source k)

/-- The source changed the key, or the note wrote it. A resolution alone
touches nothing: it decides only a key both sides changed. -/
def touched (m : Landing) (k : Nat) : Bool :=
  sourceTouched m k || (noted m k).isSome

/-- Both sides changed the key and no law settles it, so a resolution acts. -/
def disputed (m : Landing) (k : Nat) : Bool :=
  (threeWay (cellOf (m.base k)) (cellOf (m.target k)) (cellOf (m.source k))).isConflict

/-- The landing left the key's cell as the target has it. -/
def sameCell (door : Door) (σ : Nat) (m : Landing) (k : Nat) : Bool :=
  decide (cellOf (landed door σ m k) = cellOf (m.target k))

/-- The key was rewritten, untouched and with its cell unchanged. -/
def restamped (door : Door) (σ : Nat) (m : Landing) (k : Nat) : Bool :=
  !touched m k && sameCell door σ m k && decide (landed door σ m k ≠ m.target k)

/-- The keys the author answers for. -/
def written (door : Door) (σ : Nat) (m : Landing) (k : Nat) : Bool :=
  touched m k || !sameCell door σ m k

/-- Which restamped keys a door does not charge. -/
abbrev Exemption := Door → Nat → Bool

/-- The sound rule: no restamp is charged, at either door. -/
def exemptAll : Exemption := fun _ _ => true

/-- An overcharging rule: a merge exempts relation rows only, `isEdge`, and an
adoption exempts nothing. -/
def exemptEdges (isEdge : Nat → Bool) : Exemption := fun door k =>
  match door with
  | .merge => isEdge k
  | .adopt => false

def charged (rule : Exemption) (door : Door) (σ : Nat) (m : Landing) (k : Nat) : Bool :=
  written door σ m k || (restamped door σ m k && !rule door k)

def conflicted (door : Door) (m : Landing) (k : Nat) : Bool :=
  (mergeField (sideOf door m k) (cellOf (m.base k)) (cellOf (m.target k)) (cellOf (m.source k))).isConflict

/-- The charged keys among `keys` the author may not write. -/
def denied (rule : Exemption) (keys : List Nat) (door : Door) (σ : Nat) (m : Landing)
    (who : Audience) : List Nat :=
  keys.filter fun k => charged rule door σ m k && !who.mayWrite k

inductive Verdict where
  | admitted
  | conflicts (keys : List Nat)
  | refused (keys : List Nat)
  deriving DecidableEq, Repr

/-- The charged keys whose conflicts the author may not be told of: a merge
tells only an author it would admit, an adoption one who reads them. -/
def untold (rule : Exemption) (keys : List Nat) (door : Door) (σ : Nat) (m : Landing)
    (who : Audience) : List Nat :=
  match door with
  | .merge => denied rule keys door σ m who
  | .adopt => keys.filter fun k => charged rule door σ m k && !who.mayRead k

/-- What the author is told, over the home's `keys`. -/
def verdict (rule : Exemption) (keys : List Nat) (door : Door) (σ : Nat) (m : Landing)
    (who : Audience) : Verdict :=
  match keys.filter (conflicted door m) with
  | c :: clash =>
    match untold rule keys door σ m who with
    | k :: rest => .refused (k :: rest)
    | [] => .conflicts (c :: clash)
  | [] =>
    match denied rule keys door σ m who with
    | k :: rest => .refused (k :: rest)
    | [] => .admitted

/-! ## One landing -/

theorem untouched_parts {m : Landing} {k : Nat} (h : touched m k = false) :
    m.base k = m.source k ∧ noted m k = none := by
  simp only [touched, sourceTouched, Bool.or_eq_false_iff, decide_eq_false_iff_not, ne_eq,
    Decidable.not_not, Option.isSome_eq_false_iff, Option.isNone_iff_eq_none] at h
  exact h

/-- A key nothing touched lands with the target's cell, whatever it is. -/
theorem untouched_keeps_cell {door : Door} {m : Landing} {k : Nat} (σ : Nat)
    (h : touched m k = false) : cellOf (landed door σ m k) = cellOf (m.target k) := by
  obtain ⟨same, quiet⟩ := untouched_parts h
  simp only [landed, quiet]
  rw [merged_atom_reads, same]
  simp only [resolvedLaw, field_of_source_unchanged _ rfl, Outcome.cellOr]

theorem untouched_not_conflicted {door : Door} {m : Landing} {k : Nat}
    (h : touched m k = false) : conflicted door m k = false := by
  obtain ⟨same, _⟩ := untouched_parts h
  simp only [conflicted, same, field_of_source_unchanged _ rfl, Outcome.isConflict]

/-- A resolution acts only on a key its source changed, so it is charged. -/
theorem disputed_touched {m : Landing} {k : Nat} (h : disputed m k = true) : touched m k = true := by
  cases t : touched m k with
  | true => rfl
  | false =>
    have settled := untouched_not_conflicted (door := .adopt) t
    unfold conflicted sideOf mergeField at settled
    unfold disputed at h
    split at settled <;> simp_all

/-- The written keys are the touched ones: no hidden row can enter. -/
theorem written_eq_touched (door : Door) (σ : Nat) (m : Landing) (k : Nat) :
    written door σ m k = touched m k := by
  cases h : touched m k with
  | true => simp [written, h]
  | false => simp [written, sameCell, h, untouched_keeps_cell σ h]

theorem charged_exempt_all (door : Door) (σ : Nat) (m : Landing) (k : Nat) :
    charged exemptAll door σ m k = touched m k := by
  simp [charged, exemptAll, written_eq_touched]

/-- Landings touched alike and conflicting alike answer alike. -/
theorem verdict_congr {keys : List Nat} {door : Door} {σ1 σ2 : Nat} {m1 m2 : Landing}
    (who : Audience) (touch : ∀ k, touched m1 k = touched m2 k)
    (clash : ∀ k, conflicted door m1 k = conflicted door m2 k) :
    verdict exemptAll keys door σ1 m1 who = verdict exemptAll keys door σ2 m2 who ∧
    denied exemptAll keys door σ1 m1 who = denied exemptAll keys door σ2 m2 who := by
  have d : denied exemptAll keys door σ1 m1 who = denied exemptAll keys door σ2 m2 who := by
    simp only [denied, charged_exempt_all, touch]
  have c : conflicted door m1 = conflicted door m2 := funext clash
  have u : untold exemptAll keys door σ1 m1 who = untold exemptAll keys door σ2 m2 who := by
    cases door <;> simp only [untold, d, charged_exempt_all, touch]
  exact ⟨by simp only [verdict, d, c, u], d⟩

theorem admitted_charges {rule : Exemption} {keys : List Nat} {door : Door} {σ : Nat} {m : Landing}
    {who : Audience} (h : verdict rule keys door σ m who = .admitted) {k : Nat} (hk : k ∈ keys)
    (c : charged rule door σ m k = true) : who.mayWrite k = true := by
  unfold verdict at h
  split at h
  · split at h <;> simp at h
  · split at h
    · simp at h
    · next none_denied =>
      have := (List.filter_eq_nil_iff.mp none_denied) k hk
      simpa [c] using this

/-- **Conflicts are told only to the cleared.** An author told that conflicts
remain may write every key a merge charges, and read every key an adoption
charges, the conflicting ones included. Anyone else is refused, whether or
not there are conflicts. -/
theorem conflicts_told_only_to_cleared {rule : Exemption} {keys clash : List Nat} {door : Door}
    {σ : Nat} {m : Landing} {who : Audience}
    (h : verdict rule keys door σ m who = .conflicts clash) :
    clash = keys.filter (conflicted door m) ∧
    ∀ k ∈ keys, (conflicted door m k = true ∨ charged rule door σ m k = true) →
      match door with
      | .merge => who.mayWrite k = true
      | .adopt => who.mayRead k = true := by
  have clear : untold rule keys door σ m who = [] ∧ clash = keys.filter (conflicted door m) := by
    unfold verdict at h
    split at h
    · next c rest found =>
      split at h
      · simp at h
      · next none_untold => exact ⟨none_untold, by simpa [found] using h.symm⟩
    · split at h <;> simp at h
  refine ⟨clear.2, fun k hk told => ?_⟩
  have c : charged rule door σ m k = true := by
    rcases told with clashed | c
    · cases t : touched m k with
      | true => simp [charged, written, t]
      | false => simp [untouched_not_conflicted t] at clashed
    · exact c
  cases door with
  | merge => simpa [c] using (List.filter_eq_nil_iff.mp clear.1) k hk
  | adopt => simpa [c] using (List.filter_eq_nil_iff.mp clear.1) k hk

/-! ## Reachable homes -/

inductive Act where
  | commit (a : Nat) (ws : List (Nat × Cell))
  | fork (a b : Nat)
  /-- Land branch `b` on branch `a`. -/
  | land (door : Door) (a b : Nat) (res : Resolutions) (note : List (Nat × Cell))

/-- A merge lands above both branches and their base; an adoption is the
parent's next commit. -/
def landingClock (s : State) (door : Door) (ba bb : Branch) : Nat :=
  match door with
  | .merge => max (max ba.clock bb.clock) (baseClock s (mergeBase s ba.head bb.head)) + 1
  | .adopt => ba.clock + 1

/-- The landing of head `bb` on head `ba`; a target the source descends from
is itself the base. -/
def landingOf (s : State) (ba bb : Branch) (res : Resolutions) (note : List (Nat × Cell)) :
    Landing where
  base := if isAnc s.commits ba.head bb.head then atomAt s.commits ba.head
    else baseAtom s (mergeBase s ba.head bb.head)
  target := atomAt s.commits ba.head
  source := atomAt s.commits bb.head
  res := res
  note := note

/-- An adoption is one commit on the parent; a merge records both heads. -/
def parentsOf (door : Door) (ba bb : Branch) : List Nat :=
  match door with
  | .merge => [ba.head, bb.head]
  | .adopt => [ba.head]

def landOn (s : State) (door : Door) (a : Nat) (ba bb : Branch) (res : Resolutions)
    (note : List (Nat × Cell)) : State :=
  if isAnc s.commits bb.head ba.head then s
  else addCommit s ⟨parentsOf door ba bb, landingClock s door ba bb,
    landed door (landingClock s door ba bb) (landingOf s ba bb res note)⟩ a

def step (s : State) : Act → State
  | .commit a ws => FieldMergeClock.step keepTarget s (.commit a ws)
  | .fork a b => FieldMergeClock.step keepTarget s (.fork a b)
  | .land door a b res note =>
    match s.branches a, s.branches b with
    | some ba, some bb => landOn s door a ba bb res note
    | _, _ => s

def runFrom (s : State) (acts : List Act) : State := acts.foldl step s

/-- Every act from the initial home. Landings here happen whatever their
verdict, so these states include every state admission would allow. -/
def run (acts : List Act) : State := runFrom init acts

theorem run_append (acts : List Act) (act : Act) : run (acts ++ [act]) = step (run acts) act := by
  simp [run, runFrom]

theorem landing_base_common {s : State} {ba bb : Branch} {res : Resolutions}
    {note : List (Nat × Cell)} {k : Nat} {x : Atom}
    (h : (landingOf s ba bb res note).base k = some x) :
    ∃ c, Anc s.commits c ba.head ∧ Anc s.commits c bb.head ∧ atomAt s.commits c k = some x := by
  simp only [landingOf] at h
  split at h
  · next anc => exact ⟨ba.head, .refl _, reach_sound _ _ _ _ anc, h⟩
  · cases hbase : mergeBase s ba.head bb.head with
    | none => simp [hbase, baseAtom] at h
    | some c =>
      obtain ⟨ancA, ancB⟩ := merge_base_common hbase
      exact ⟨c, ancA, ancB, by simpa [hbase, baseAtom] using h⟩

theorem inv_land {s : State} (hs : Inv s) (door : Door) (a : Nat) (ba bb : Branch)
    (hA : ∃ hm, s.commits ba.head = some hm ∧ hm.clock ≤ ba.clock)
    (hB : ∃ hm, s.commits bb.head = some hm ∧ hm.clock ≤ bb.clock)
    (res : Resolutions) (note : List (Nat × Cell)) : Inv (landOn s door a ba bb res note) := by
  obtain ⟨am, hAm, hAle⟩ := hA
  obtain ⟨bm, hBm, hBle⟩ := hB
  unfold landOn
  split
  · exact hs
  have clkA : ba.clock < landingClock s door ba bb := by
    cases door <;> simp only [landingClock] <;> omega
  have heads : ∀ p ∈ parentsOf door ba bb, p = ba.head ∨
      (p = bb.head ∧ bb.clock < landingClock s door ba bb) := by
    intro p hp
    cases door <;> simp only [parentsOf, List.mem_cons, List.not_mem_nil, or_false] at hp
    · refine hp.imp id fun e => ⟨e, ?_⟩
      simp only [landingClock]; omega
    · exact .inl hp
  generalize landingClock s door ba bb = σ at clkA heads
  have below : ∀ p ∈ parentsOf door ba bb, ∃ pm, s.commits p = some pm ∧ pm.clock < σ := by
    intro p hp
    rcases heads p hp with rfl | ⟨rfl, clkB⟩
    · exact ⟨am, hAm, by omega⟩
    · exact ⟨bm, hBm, by omega⟩
  apply inv_addCommit hs
  · exact below
  · intro k x hx
    simp only [landed] at hx
    split at hx
    · exact Nat.le_of_eq (store_some hx).1
    · simp only [mergedAtom] at hx
      split at hx
      · have := hs.stamps _ _ hAm k x (by simpa [landingOf, atomAt, hAm] using hx)
        simp only; omega
      · exact Nat.le_of_eq (store_some hx).1
  · intro k p hp c1 hanc a1 a2 h1 h2
    have fresh : a2.stamp = σ → Dom a1 a2 := by
      intro e
      obtain ⟨pm, hpm, lt⟩ := below p hp
      have := below_clock hs hanc hpm h1
      exact dom_fresh (by omega)
    simp only [landed] at h2
    split at h2
    · exact fresh (store_some h2).1
    · simp only [mergedAtom] at h2
      split at h2
      · rename_i hk
        have hT : atomAt s.commits ba.head k = some a2 := h2
        rcases heads p hp with rfl | ⟨rfl, _⟩
        · exact hs.dom k c1 _ hanc a1 a2 h1 hT
        · rcases keep_cases hk with e | ⟨bx, sx, hb, hsx, hst⟩
          · have hS : atomAt s.commits bb.head k = some a2 := e.symm.trans hT
            exact hs.dom k c1 _ hanc a1 a2 h1 hS
          · obtain ⟨β, ancA, ancB, hβ⟩ := landing_base_common hb
            have d1 := hs.dom k c1 _ hanc a1 sx h1 hsx
            have d2 := hs.dom k β _ ancA bx a2 hβ hT
            have d3 := hs.dom k β _ ancB bx sx hβ hsx
            refine ⟨by have := d1.1; have := d2.1; omega, fun e => ?_⟩
            have e1 : a1.stamp = sx.stamp := by have := d1.1; have := d2.1; omega
            have e2 : bx.stamp = a2.stamp := by have := d1.1; have := d2.1; omega
            rw [d1.2 e1, ← d3.2 hst, d2.2 e2]
      · exact fresh (store_some h2).1

theorem inv_act {s : State} (hs : Inv s) (act : Act) : Inv (step s act) := by
  cases act with
  | commit a ws => exact inv_step hs (.commit a ws)
  | fork a b => exact inv_step hs (.fork a b)
  | land door a b res note =>
    simp only [step]
    split
    · next ba bb ha hb => exact inv_land hs door a ba bb (hs.heads a ba ha) (hs.heads b bb hb) res note
    · exact hs

theorem inv_runFrom : ∀ (acts : List Act) {s : State}, Inv s → Inv (runFrom s acts)
  | [], _, hs => hs
  | act :: acts, _, hs => inv_runFrom acts (inv_act hs act)

/-- Clocks rise and stamps stay Lamport-sound in every reachable home. -/
theorem reachable_inv (acts : List Act) : Inv (run acts) := inv_runFrom acts inv_init

/-- **A target-only row is restamped, not changed.** In any reachable home,
let a branch land on another whose row `k` the base and the source lack, with
no note and no resolution there. The landing commit holds the same cell at the
landing's own clock, above the atom it replaces; along all its ancestry the
key's stamps rise to it and a stamp still names one cell; and the key is a
restamped one, not a written one. -/
theorem target_only_restamp_preserves_value_and_clock (acts : List Act) (door : Door) (a b : Nat)
    (res : Resolutions) (note : List (Nat × Cell)) (ba bb : Branch)
    (ha : (run acts).branches a = some ba) (hb : (run acts).branches b = some bb)
    (ahead : isAnc (run acts).commits bb.head ba.head = false) (k v n : Nat)
    (base : (landingOf (run acts) ba bb res note).base k = none)
    (target : atomAt (run acts).commits ba.head k = some ⟨n, .present v⟩)
    (source : atomAt (run acts).commits bb.head k = none)
    (unresolved : res k = none) (quiet : FieldMergeClock.written note k = none) :
    (run (acts ++ [.land door a b res note])).branches a =
      some ⟨(run acts).next, landingClock (run acts) door ba bb⟩ ∧
    atomAt (run (acts ++ [.land door a b res note])).commits (run acts).next k =
      some ⟨landingClock (run acts) door ba bb, .present v⟩ ∧
    n < landingClock (run acts) door ba bb ∧
    (∀ c x, Anc (run (acts ++ [.land door a b res note])).commits c (run acts).next →
      atomAt (run (acts ++ [.land door a b res note])).commits c k = some x →
      x.stamp ≤ landingClock (run acts) door ba bb ∧
        (x.stamp = landingClock (run acts) door ba bb → x.cell = .present v)) ∧
    restamped door (landingClock (run acts) door ba bb) (landingOf (run acts) ba bb res note) k = true ∧
    written door (landingClock (run acts) door ba bb) (landingOf (run acts) ba bb res note) k = false := by
  have next : run (acts ++ [.land door a b res note]) =
      addCommit (run acts) ⟨parentsOf door ba bb, landingClock (run acts) door ba bb,
        landed door (landingClock (run acts) door ba bb) (landingOf (run acts) ba bb res note)⟩ a := by
    rw [run_append]
    simp only [step, ha, hb, landOn, ahead, Bool.false_eq_true, ite_false]
  have side : sideOf door (landingOf (run acts) ba bb res note) k = none := by
    cases door <;> simp [sideOf, landingOf, unresolved]
  have still : noted (landingOf (run acts) ba bb res note) k = none := quiet
  have stored : landed door (landingClock (run acts) door ba bb) (landingOf (run acts) ba bb res note) k =
      some ⟨landingClock (run acts) door ba bb, .present v⟩ := by
    simp only [landed, still, side, base]
    simp [landingOf, target, source, mergedAtom, keepTarget, unchanged, resolvedLaw, mergeField,
      threeWay, cellOf, Outcome.cellOr, store]
  have older : n < landingClock (run acts) door ba bb := by
    obtain ⟨hm, hh, hle⟩ := (reachable_inv acts).heads a ba ha
    have : n ≤ hm.clock := (reachable_inv acts).stamps _ _ hh k _ (by simpa [atomAt, hh] using target)
    cases door <;> simp only [landingClock] <;> omega
  have atom : atomAt (run (acts ++ [.land door a b res note])).commits (run acts).next k =
      some ⟨landingClock (run acts) door ba bb, .present v⟩ := by
    rw [next]; simp [addCommit, atomAt, upd, stored]
  have free : touched (landingOf (run acts) ba bb res note) k = false := by
    simp [touched, sourceTouched, still, base]
    simp [landingOf, source]
  refine ⟨by rw [next]; simp [addCommit, upd], atom, older, ?_, ?_, ?_⟩
  · intro c x hanc hx
    have d := (reachable_inv (acts ++ [.land door a b res note])).dom k c _ hanc x _ hx atom
    exact ⟨d.1, d.2⟩
  · simp only [restamped, free, sameCell, stored]
    simp [landingOf, target, cellOf]
    omega
  · rw [written_eq_touched, free]

/-! ## Non-interference -/

/-- **Hidden rows do not change the answer.** Take any landing, at either
door, and two targets for it that agree on every key its author can read and
every key the landing touches. With restamps exempt the author gets one
verdict and one set of denied keys, whatever the hidden rows are and whatever
they did to the clock, and reads the same cells in what landed. -/
theorem restamp_exclusion_s8_noninterference (door : Door) (who : Audience) (m : Landing)
    (t1 t2 : Nat → Option Atom) (σ1 σ2 : Nat) (keys : List Nat)
    (agree : ∀ k, who.mayRead k = true ∨ touched m k = true → t1 k = t2 k) :
    verdict exemptAll keys door σ1 { m with target := t1 } who =
      verdict exemptAll keys door σ2 { m with target := t2 } who ∧
    denied exemptAll keys door σ1 { m with target := t1 } who =
      denied exemptAll keys door σ2 { m with target := t2 } who ∧
    ∀ k, who.mayRead k = true →
      cellOf (landed door σ1 { m with target := t1 } k) =
        cellOf (landed door σ2 { m with target := t2 } k) := by
  have touch : ∀ t k, touched { m with target := t } k = touched m k := by
    intro t k; cases door <;> rfl
  obtain ⟨v, d⟩ := verdict_congr (keys := keys) (σ1 := σ1) (σ2 := σ2) who
    (m1 := { m with target := t1 }) (m2 := { m with target := t2 }) (door := door)
    (fun k => (touch t1 k).trans (touch t2 k).symm) (fun k => by
      cases h : touched m k with
      | true =>
        have := agree k (.inr h)
        cases door <;> simp only [conflicted, sideOf, this]
      | false =>
        rw [untouched_not_conflicted ((touch t1 k).trans h),
          untouched_not_conflicted ((touch t2 k).trans h)])
  refine ⟨v, d, fun k hk => ?_⟩
  have same := agree k (.inl hk)
  simp only [landed, noted]
  split
  · simp only [store_reads]
  · simp only [merged_atom_reads, same]
    cases door <;> rfl

/-- One step of two histories: an act both make, or a commit that differs
between them. -/
inductive Event where
  | shared (act : Act)
  | hidden (a : Nat) (first second : List (Nat × Cell))

def Event.inFirst : Event → Act
  | .shared act => act
  | .hidden a first _ => .commit a first

def Event.inSecond : Event → Act
  | .shared act => act
  | .hidden a _ second => .commit a second

/-- The differing commits write only rows `who` cannot read. -/
def HiddenFrom (who : Audience) : Event → Prop
  | .shared _ => True
  | .hidden _ first second => ∀ w ∈ first ++ second, who.mayRead w.1 = false

/-- Two homes with one commit graph whose rows agree wherever `who` reads. -/
structure Alike (who : Audience) (s1 s2 : State) : Prop where
  next : s1.next = s2.next
  branches : s1.branches = s2.branches
  shape : ∀ c, (s1.commits c).map (fun cm => (cm.parents, cm.clock)) =
    (s2.commits c).map (fun cm => (cm.parents, cm.clock))
  rows : ∀ c k, who.mayRead k = true → atomAt s1.commits c k = atomAt s2.commits c k

theorem alike_reach {who : Audience} {s1 s2 : State} (h : Alike who s1 s2) :
    ∀ fuel x c, reach s1.commits fuel x c = reach s2.commits fuel x c
  | 0, _, _ => rfl
  | fuel + 1, x, c => by
    have shape := h.shape c
    simp only [reach]
    cases h1 : s1.commits c with
    | none => cases h2 : s2.commits c with
      | none => rfl
      | some m2 => simp [h1, h2] at shape
    | some m1 => cases h2 : s2.commits c with
      | none => simp [h1, h2] at shape
      | some m2 =>
        simp only [h1, h2, Option.map_some, Option.some.injEq, Prod.mk.injEq] at shape
        simp only [shape.1]
        rw [funext fun p => alike_reach h fuel x p]

theorem alike_isAnc {who : Audience} {s1 s2 : State} (h : Alike who s1 s2) (x c : Nat) :
    isAnc s1.commits x c = isAnc s2.commits x c := alike_reach h _ x c

theorem alike_mergeBase {who : Audience} {s1 s2 : State} (h : Alike who s1 s2) (x y : Nat) :
    mergeBase s1 x y = mergeBase s2 x y := by
  simp only [mergeBase, h.next, alike_isAnc h]

theorem alike_clock {who : Audience} {s1 s2 : State} (h : Alike who s1 s2) (door : Door)
    (ba bb : Branch) :
    landingClock s1 door ba bb = landingClock s2 door ba bb := by
  have base : ∀ c, baseClock s1 c = baseClock s2 c := by
    intro c
    cases c with
    | none => rfl
    | some c =>
      have shape := h.shape c
      simp only [baseClock, Option.bind_some]
      cases h1 : s1.commits c <;> cases h2 : s2.commits c <;> simp_all
  simp only [landingClock, alike_mergeBase h, base]

theorem alike_landing {who : Audience} {s1 s2 : State} (h : Alike who s1 s2) (ba bb : Branch)
    (res : Resolutions) (note : List (Nat × Cell)) {k : Nat} (hk : who.mayRead k = true) :
    (landingOf s1 ba bb res note).base k = (landingOf s2 ba bb res note).base k ∧
    (landingOf s1 ba bb res note).target k = (landingOf s2 ba bb res note).target k ∧
    (landingOf s1 ba bb res note).source k = (landingOf s2 ba bb res note).source k := by
  refine ⟨?_, h.rows _ k hk, h.rows _ k hk⟩
  simp only [landingOf, alike_isAnc h, alike_mergeBase h]
  split
  · exact h.rows _ k hk
  · cases mergeBase s2 ba.head bb.head with
    | none => rfl
    | some c => simpa [baseAtom] using h.rows c k hk

theorem alike_landed {who : Audience} {s1 s2 : State} (h : Alike who s1 s2) (door : Door)
    (ba bb : Branch) (res : Resolutions) (note : List (Nat × Cell)) {k : Nat}
    (hk : who.mayRead k = true) :
    landed door (landingClock s1 door ba bb) (landingOf s1 ba bb res note) k =
      landed door (landingClock s2 door ba bb) (landingOf s2 ba bb res note) k := by
  obtain ⟨b, t, s⟩ := alike_landing h ba bb res note hk
  simp only [landed, b, t, s, alike_clock h]
  cases door <;> rfl

theorem alike_addCommit {who : Audience} {s1 s2 : State} (h : Alike who s1 s2) (a : Nat)
    (parents : List Nat) (clock : Nat) {rows1 rows2 : Nat → Option Atom}
    (same : ∀ k, who.mayRead k = true → rows1 k = rows2 k) :
    Alike who (addCommit s1 ⟨parents, clock, rows1⟩ a) (addCommit s2 ⟨parents, clock, rows2⟩ a) where
  next := by simp [addCommit, h.next]
  branches := by simp [addCommit, h.next, h.branches]
  shape := by
    intro c
    simp only [addCommit, upd, h.next]
    split
    · rfl
    · exact h.shape c
  rows := by
    intro c k hk
    simp only [addCommit, atomAt, upd, h.next]
    split
    · simpa using same k hk
    · exact h.rows c k hk

theorem hidden_write {who : Audience} {ws : List (Nat × Cell)} {k : Nat}
    (hidden : ∀ w ∈ ws, who.mayRead w.1 = false) (hk : who.mayRead k = true) :
    FieldMergeClock.written ws k = none := by
  simp only [FieldMergeClock.written, Option.map_eq_none_iff, List.find?_eq_none, beq_iff_eq]
  intro w hw e
  have := hidden w hw
  rw [e, hk] at this
  simp at this

/-- Commits whose shared keys get the same writes keep two homes alike. -/
theorem alike_commit {who : Audience} {s1 s2 : State} (h : Alike who s1 s2) (a : Nat)
    {ws1 ws2 : List (Nat × Cell)}
    (same : ∀ k, who.mayRead k = true →
      FieldMergeClock.written ws1 k = FieldMergeClock.written ws2 k) :
    Alike who (FieldMergeClock.step keepTarget s1 (.commit a ws1))
      (FieldMergeClock.step keepTarget s2 (.commit a ws2)) := by
  simp only [FieldMergeClock.step, h.branches]
  cases s2.branches a with
  | none => exact h
  | some br =>
    have shape := h.shape br.head
    have rows := h.rows br.head
    cases h1 : s1.commits br.head with
    | none => cases h2 : s2.commits br.head with
      | none => simpa [h1, h2] using h
      | some m2 => simp [h1, h2] at shape
    | some m1 => cases h2 : s2.commits br.head with
      | none => simp [h1, h2] at shape
      | some m2 =>
        simp only [h1, h2]
        refine alike_addCommit h a _ _ fun k hk => ?_
        have := rows k hk
        simp only [atomAt, h1, h2, Option.bind_some] at this
        simp only [commitRows, same k hk, this]

theorem alike_step {who : Audience} {s1 s2 : State} (h : Alike who s1 s2) (e : Event)
    (ok : HiddenFrom who e) : Alike who (step s1 e.inFirst) (step s2 e.inSecond) := by
  cases e with
  | hidden a first second =>
    refine alike_commit h a fun k hk => ?_
    rw [hidden_write (fun w hw => ok w (List.mem_append_left _ hw)) hk,
      hidden_write (fun w hw => ok w (List.mem_append_right _ hw)) hk]
  | shared act =>
    cases act with
    | commit a ws => exact alike_commit h a fun _ _ => rfl
    | fork a b =>
      simp only [Event.inFirst, Event.inSecond, step, FieldMergeClock.step, h.branches]
      split
      · exact ⟨h.next, by simp, h.shape, h.rows⟩
      · exact h
    | land door a b res note =>
      simp only [Event.inFirst, Event.inSecond, step, h.branches]
      split
      · next ba bb _ _ =>
        simp only [landOn, alike_isAnc h]
        split
        · exact h
        · rw [alike_clock h]
          refine alike_addCommit h a _ _ fun k hk => ?_
          rw [← alike_clock h]
          rw [alike_landed h door ba bb res note hk]
          rw [alike_clock h]
      · exact h

theorem alike_run {who : Audience} : ∀ (events : List Event) {s1 s2 : State}, Alike who s1 s2 →
    (∀ e ∈ events, HiddenFrom who e) →
    Alike who (runFrom s1 (events.map Event.inFirst)) (runFrom s2 (events.map Event.inSecond))
  | [], _, _, h, _ => h
  | e :: rest, _, _, h, ok =>
    alike_run rest (alike_step h e (ok e (List.mem_cons_self ..)))
      fun x hx => ok x (List.mem_cons_of_mem _ hx)

/-- **Hidden histories do not change the answer.** Let two histories run from
one fresh home through any interleaving of commits, forks and landings,
differing only in commits to rows `who` cannot read. Landing any branch on any
other, where the landing itself touches no row `who` cannot read, then gives
one verdict and one set of denied keys, and stores the same atom at every key
`who` can read. -/
theorem hidden_history_noninterference (who : Audience) (events : List Event)
    (hidden : ∀ e ∈ events, HiddenFrom who e) (door : Door) (ba bb : Branch) (res : Resolutions)
    (note : List (Nat × Cell)) (keys : List Nat)
    (own1 : ∀ k, who.mayRead k = false →
      touched (landingOf (run (events.map Event.inFirst)) ba bb res note) k = false)
    (own2 : ∀ k, who.mayRead k = false →
      touched (landingOf (run (events.map Event.inSecond)) ba bb res note) k = false) :
    verdict exemptAll keys door (landingClock (run (events.map Event.inFirst)) door ba bb)
        (landingOf (run (events.map Event.inFirst)) ba bb res note) who =
      verdict exemptAll keys door (landingClock (run (events.map Event.inSecond)) door ba bb)
        (landingOf (run (events.map Event.inSecond)) ba bb res note) who ∧
    denied exemptAll keys door (landingClock (run (events.map Event.inFirst)) door ba bb)
        (landingOf (run (events.map Event.inFirst)) ba bb res note) who =
      denied exemptAll keys door (landingClock (run (events.map Event.inSecond)) door ba bb)
        (landingOf (run (events.map Event.inSecond)) ba bb res note) who ∧
    ∀ k, who.mayRead k = true →
      landed door (landingClock (run (events.map Event.inFirst)) door ba bb)
          (landingOf (run (events.map Event.inFirst)) ba bb res note) k =
        landed door (landingClock (run (events.map Event.inSecond)) door ba bb)
          (landingOf (run (events.map Event.inSecond)) ba bb res note) k := by
  have h : Alike who (run (events.map Event.inFirst)) (run (events.map Event.inSecond)) :=
    alike_run events ⟨rfl, rfl, fun _ => rfl, fun _ _ _ => rfl⟩ hidden
  obtain ⟨v, d⟩ := verdict_congr (keys := keys) (door := door) who
    (σ1 := landingClock (run (events.map Event.inFirst)) door ba bb)
    (σ2 := landingClock (run (events.map Event.inSecond)) door ba bb)
    (m1 := landingOf (run (events.map Event.inFirst)) ba bb res note)
    (m2 := landingOf (run (events.map Event.inSecond)) ba bb res note)
    (fun k => by
      cases hk : who.mayRead k with
      | true =>
        obtain ⟨b, _, s⟩ := alike_landing h ba bb res note hk
        simp only [touched, sourceTouched, b, s]
        cases door <;> rfl
      | false => rw [own1 k hk, own2 k hk])
    (fun k => by
      cases hk : who.mayRead k with
      | true =>
        obtain ⟨b, t, s⟩ := alike_landing h ba bb res note hk
        simp only [conflicted, b, t, s]
        cases door <;> rfl
      | false => rw [untouched_not_conflicted (own1 k hk), untouched_not_conflicted (own2 k hk)])
  exact ⟨v, d, fun k hk => alike_landed h door ba bb res note hk⟩

/-! ## Confinement -/

/-- The cell branch `a` shows at `k`. -/
def headCell (s : State) (a k : Nat) : Cell :=
  cellOf ((s.branches a).bind fun br => atomAt s.commits br.head k)

/-- **Exempting restamps exempts no write.** A key whose cell the landing
changes, or that its source, a resolution or its note touched, is written and
charged, at either door. So in any reachable home an admitted landing changes,
among the home's keys, only rows its author may write. -/
theorem authored_writes_remain_confined :
    (∀ (door : Door) (σ : Nat) (m : Landing) (k : Nat),
      (cellOf (landed door σ m k) ≠ cellOf (m.target k) ∨ m.base k ≠ m.source k ∨
        disputed m k = true ∨ (noted m k).isSome = true) →
      written door σ m k = true ∧ charged exemptAll door σ m k = true) ∧
    (∀ (acts : List Act) (door : Door) (who : Audience) (a b : Nat) (res : Resolutions)
      (note : List (Nat × Cell)) (ba bb : Branch) (keys : List Nat),
      (run acts).branches a = some ba → (run acts).branches b = some bb →
      verdict exemptAll keys door (landingClock (run acts) door ba bb)
        (landingOf (run acts) ba bb res note) who = .admitted →
      ∀ k ∈ keys, headCell (run (acts ++ [.land door a b res note])) a k ≠ headCell (run acts) a k →
        who.mayWrite k = true) := by
  have charge : ∀ (door : Door) (σ : Nat) (m : Landing) (k : Nat),
      (cellOf (landed door σ m k) ≠ cellOf (m.target k) ∨ m.base k ≠ m.source k ∨
        disputed m k = true ∨ (noted m k).isSome = true) →
      written door σ m k = true ∧ charged exemptAll door σ m k = true := by
    intro door σ m k h
    have w : written door σ m k = true := by
      rcases h with h | h | h | h
      case inr.inr.inl => simp [written, disputed_touched h]
      all_goals simp [written, touched, sourceTouched, sameCell, h]
    exact ⟨w, by simp [charged, w]⟩
  refine ⟨charge, ?_⟩
  intro acts door who a b res note ba bb keys ha hb admitted k hk changed
  refine admitted_charges admitted hk (charge door _ _ k (.inl fun same => changed ?_)).2
  rw [run_append]
  simp only [step, ha, hb, landOn]
  split
  · rfl
  · simpa [headCell, addCommit, upd, atomAt, ha, landingOf] using same

/-! ## The leak -/

/-- An author who reads and writes every key but `7`. -/
def author : Audience := ⟨fun k => k != 7, fun k => k != 7⟩

/-- Main holds key 3; branch 1 forks from it and changes key 3, while another
team commits `theirs` to main. -/
def teamsAtWork (theirs : List (Nat × Cell)) : List Act :=
  [.commit 0 [(3, .present 2)], .fork 1 0, .commit 1 [(3, .present 4)], .commit 0 theirs]

/-- The author's landing of branch 1 on main, judged over keys 3 and 7. -/
def answer (rule : Exemption) (door : Door) (theirs : List (Nat × Cell)) : Option Verdict :=
  match (run (teamsAtWork theirs)).branches 0, (run (teamsAtWork theirs)).branches 1 with
  | some ba, some bb => some (verdict rule [3, 7] door (landingClock (run (teamsAtWork theirs)) door ba bb)
      (landingOf (run (teamsAtWork theirs)) ba bb (fun _ => none) []) author)
  | _, _ => none

/-- **Charging restamps leaks hidden rows.** Every restamped key a door does
not exempt, and its author may not write, is denied. So with another team's
one row on main, which the author cannot read, charging restamps turns both
the merge and the adoption from admitted into a refusal that counts that row,
though the author's branch is the same in both homes. Exempting the key as a
relation row repairs the merge door alone; exempting every restamp admits all
four. -/
theorem charging_restamp_leaks_hidden_rows :
    (∀ (rule : Exemption) (door : Door) (σ : Nat) (m : Landing) (who : Audience) (keys : List Nat)
      (k : Nat), k ∈ keys → restamped door σ m k = true → rule door k = false →
      who.mayWrite k = false → k ∈ denied rule keys door σ m who) ∧
    answer (exemptEdges fun _ => false) .merge [] = some .admitted ∧
    answer (exemptEdges fun _ => false) .merge [(7, .present 5)] = some (.refused [7]) ∧
    answer (exemptEdges fun _ => false) .adopt [] = some .admitted ∧
    answer (exemptEdges fun _ => false) .adopt [(7, .present 5)] = some (.refused [7]) ∧
    answer (exemptEdges fun k => k == 7) .merge [(7, .present 5)] = some .admitted ∧
    answer (exemptEdges fun k => k == 7) .adopt [(7, .present 5)] = some (.refused [7]) ∧
    answer exemptAll .merge [] = some .admitted ∧
    answer exemptAll .merge [(7, .present 5)] = some .admitted ∧
    answer exemptAll .adopt [] = some .admitted ∧
    answer exemptAll .adopt [(7, .present 5)] = some .admitted := by
  refine ⟨?_, by decide, by decide, by decide, by decide, by decide, by decide, by decide,
    by decide, by decide, by decide⟩
  intro rule door σ m who keys k hk h exempt locked
  simp [denied, hk, charged, h, exempt, locked]

/-! ## Executable vector -/

def doorOf : Nat → Door
  | 0 => .merge
  | _ => .adopt

/-- The resolution code: none, target or source. -/
def resolutionOf : Nat → Option Side
  | 0 => none
  | 1 => some .target
  | _ => some .source

def verdictCode : Verdict → Nat
  | .admitted => 0
  | .conflicts _ => 1
  | .refused _ => 2

def bit (b : Bool) : Nat := if b then 1 else 0

/-- Key 1 alone: its base, target and source cells, with FieldMerge's stamps
for each side, a resolution, and a note that writes cell `noteCell - 1`. -/
def oneKey (b t s res noteCell : Nat) : Landing where
  base := fun _ => store (decodeCell b) 1
  target := fun _ => sideAtom (decodeCell b) (decodeCell t) 2
  source := fun _ => sideAtom (decodeCell b) (decodeCell s) 3
  res := fun _ => resolutionOf res
  note := if noteCell = 0 then [] else [(1, decodeCell (noteCell - 1))]

def writer : Audience := ⟨fun _ => true, fun _ => true⟩
def reader : Audience := ⟨fun _ => true, fun _ => false⟩
def outsider : Audience := ⟨fun _ => false, fun _ => false⟩

/-- `[door, base, target, source, resolution, note]`, then whether the key is
written and restamped, the cell and stamp that land (stamp 0 for no atom) when
the target stands at clock 2 and the source at clock 3, and the answer to an author who writes the key, to one who only reads
it and to one who does neither. The last number is the answer to that last
author had the door charged restamps. -/
def restampRowCheck : List Nat → Bool
  | [door, b, t, s, res, note, isWritten, isRestamped, cell, stamp, writes, reads, neither,
      overcharged] =>
    let m := oneKey b t s res note
    let d := doorOf door
    let σ := landingClock init d ⟨0, 2⟩ ⟨0, 3⟩
    let atom := landed d σ m 1
    let told := fun rule who => verdictCode (verdict rule [1] d σ m who)
    bit (written d σ m 1) == isWritten && bit (restamped d σ m 1) == isRestamped &&
    encodeCell (cellOf atom) == cell && (atom.map (·.stamp)).getD 0 == stamp &&
    told exemptAll writer == writes && told exemptAll reader == reads &&
    told exemptAll outsider == neither &&
    told (exemptEdges fun _ => false) outsider == overcharged
  | _ => false

def restampVector : Array Nat :=
  #[0, 0, 5, 0, 0, 0,  0, 1, 5, 4,  0, 0, 0, 2,
    1, 0, 5, 0, 0, 0,  0, 1, 5, 3,  0, 0, 0, 2,
    0, 0, 1, 0, 0, 0,  0, 1, 1, 4,  0, 0, 0, 2,
    0, 5, 6, 5, 0, 0,  0, 0, 6, 2,  0, 0, 0, 0,
    1, 5, 5, 5, 0, 0,  0, 0, 5, 1,  0, 0, 0, 0,
    0, 5, 5, 6, 0, 0,  1, 0, 6, 4,  0, 2, 2, 2,
    1, 5, 5, 6, 0, 0,  1, 0, 6, 3,  0, 2, 2, 2,
    0, 5, 6, 6, 0, 0,  1, 0, 6, 4,  0, 2, 2, 2,
    0, 5, 6, 7, 0, 0,  1, 0, 6, 4,  1, 2, 2, 2,
    0, 5, 6, 7, 1, 0,  1, 0, 6, 4,  0, 2, 2, 2,
    0, 5, 6, 7, 2, 0,  1, 0, 7, 4,  0, 2, 2, 2,
    1, 5, 6, 7, 2, 0,  1, 0, 6, 3,  1, 1, 2, 2,
    0, 0, 5, 0, 1, 0,  0, 1, 5, 4,  0, 0, 0, 2,
    0, 0, 5, 0, 2, 0,  0, 1, 5, 4,  0, 0, 0, 2,
    0, 0, 5, 0, 0, 6,  1, 0, 5, 4,  0, 2, 2, 2,
    0, 0, 5, 0, 0, 10, 1, 0, 9, 4,  0, 2, 2, 2,
    1, 0, 5, 0, 0, 2,  1, 0, 1, 3,  0, 2, 2, 2,
    0, 0, 0, 8, 0, 0,  1, 0, 8, 4,  0, 2, 2, 2]

/-- **Non-vacuity.** Each listed landing stores and charges what the row says:
a target-only key is restamped at the landing's clock and costs its author
nothing, unless the door charges restamps; every touched key is charged; and
only an author cleared for it hears of a conflict. -/
theorem restamp_noninterference_vector :
    (rows 14 restampVector.toList).all restampRowCheck = true := by
  decide +kernel

end RestampNonInterference
