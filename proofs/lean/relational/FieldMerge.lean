/-
Why a field-granular three-way merge resolves each field on its own, keeps
an explicit Clear apart from Absent, and writes each merged key as a stamped
atom that reads back exactly the merged cell.

`worth_relational` stores every declared field of an entity as its own
aspect: the key is `(entity, aspect)` and the key's cell is Absent (never
written, no atom), Clear (an explicit empty-cell tombstone atom) or
Present `v`. A branch merge decides each key against a base `B`, the target
`T` and the source `S`: unchanged on the source keeps `T`, unchanged on the
target takes `S`, equal on both sides keeps `T`, and anything else is a
conflict unless the caller resolved that one field by side. This file
proves:

* `merge_row_exact`, `merge_row_refused`: a row merges exactly when every
  field merges on its own, and then each field holds its own per-field
  three-way result; an unresolved conflict on any field refuses the row.
* `sibling_ignores_resolution`: resolving field `f1` by either side (or not
  at all) leaves every sibling field `f2 ≠ f1` at its own per-field result,
  computed with its own resolution only.
* `clean_edit_survives`: a field only one side changed takes that side's
  cell in every merged row, whatever any field's resolution says.
* `absent_only_from_absent`, `clear_survives`: on the rows a history can
  reach (a field is never removed, only cleared, so a side is Absent only
  where the base is) a merged Absent means both sides are Absent, and a
  Clear against an untouched other side survives as Clear.
* `merged_atom_reads`: the merge's per-key write, a fresh stamped atom or
  the target's atom kept as is, reads back exactly the merged cell, Clear
  included: Clear is stored as a tombstone atom, never as a removal.

`FieldMergeClock.lean` proves that the Lamport merge clock makes the merge's
O(1) base-versus-side stamp skip sound, using `keepTarget` from this file.

Conformance: `mergeVector` lists two-field rows `[b1, b2, t1, t2, s1, s2,
m1, m2, c1, c2]` (cell `0` Absent, `1` Clear, `v ≥ 2` Present `v`) with a
source-side resolution on field 1 and none on field 2.
`crates/worth-home/tests/suite/field_merge_vectors.rs` replays each
row through a real branch merge and requires the listed merged cells and
conflicts.
-/

/- Assumptions & Code-Path Map
System guarantee: a row merges per field aspect (`merge_row_exact`,
`merge_row_refused`); one field's resolution never touches a sibling
(`sibling_ignores_resolution`, `clean_edit_survives`); an explicit Clear is
never collapsed into Absent by the decision (`absent_only_from_absent`,
`clear_survives`) or by the write (`merged_atom_reads`).

Assumptions:
  A1 Keys are field aspects and resolutions are per key: `Resolutions` maps
     a field to its own optional side. Production: `Resolutions::choice`
     looks a resolution up by the key itself
     (crates/worth-relational/src/git/merge.rs). Killed by the mutant that
     applies one field's side to the whole row.
  A2 The per-key decision is the three-way rule `threeWay`, with a side
     resolution consulted only for a conflict: `decide`
     (crates/worth-relational/src/git/decision.rs) over `agree` and `kept`
     (crates/worth-relational/src/git/laws.rs). Production compares target
     and source by cell, never by stamp (`agree`). Killed by the mutant that
     keeps the target when only the target is unchanged.
  A3 Clear is a cell value: the write of a merged Clear is a tombstone atom
     (crates/worth-relational/src/rows/bundle.rs stores an empty cell, not
     a removal). Killed by the mutant that stores a Clear as a removal.
  A4 Rows are reachable (`Reachable`): a side's field is Absent only where
     the base's is, because fields are only ever cleared. Needed only by
     `absent_only_from_absent`; the vector rows satisfy it and the replay
     checks it.
  A5 A merged key keeps the target's atom unwritten only when the merged
     cell is the target's and either both sides hold the same atom or the
     source kept the base's stamp (`keepTarget`); every other merged key is
     written with the merge commit's stamp. This is what makes the stamp
     skip sound (`FieldMergeClock.lamport_sound`); the naive rule, keep
     whenever the merged cell is the target's, is refuted there by
     `naive_keep_breaks_lamport`. A base and a source that both lack the
     key are not `unchanged`: the source may have written and removed the
     key since (crates/worth-relational/src/git/decision.rs `keeps_target`).
  Reachability: `merge_vector_conforms` evaluates the model by `decide` on
  concrete rows covering one-sided edits, equal edits, Clear against an
  untouched side, Absent-versus-Clear conflicts and refusal.

Modeled Rust paths: crates/worth-relational/src/git/merge.rs (`merge_rows`,
  `Resolutions::choice`), crates/worth-relational/src/git/decision.rs (`decide`,
  `keeps_target`), crates/worth-relational/src/git/laws.rs (`agree`, `kept`),
  crates/worth-relational/src/rows/bundle.rs (a Clear cell is an atom with an
  empty cell).

Unmodeled Rust paths: the aspect laws other than ThreeWay (counters,
  last-writer-wins, additive sets, prefer-richer: Verus-proved in
  worth-merge; `FieldMergeClock` takes the merged cell from an arbitrary
  law), manual-field escalation, phases within a commit and disclosure.
  CrissCross.lean models several merge bases, edges, lineage rows and
  derived outputs.

Rust witnesses:
  crates/worth-home/tests/suite/field_merge_vectors.rs::every_field_merges_as_the_lean_model_records
-/

namespace FieldMerge

/-- One field aspect's cell. `absent`: never written, no atom. -/
inductive Cell where
  | absent
  | clear
  | present (v : Nat)
  deriving DecidableEq, Repr

inductive Side where
  | target
  | source
  deriving DecidableEq, Repr

inductive Outcome where
  | merged (c : Cell)
  | conflict
  deriving DecidableEq, Repr

/-- The per-key three-way decision against base `b`. -/
def threeWay (b t s : Cell) : Outcome :=
  if b = s then .merged t
  else if b = t then .merged s
  else if t = s then .merged t
  else .conflict

def pick : Side → Cell → Cell → Cell
  | .target, t, _ => t
  | .source, _, s => s

/-- One field: its three-way result, a conflict resolved by its own side. -/
def mergeField (side : Option Side) (b t s : Cell) : Outcome :=
  match threeWay b t s, side with
  | .conflict, some sd => .merged (pick sd t s)
  | o, _ => o

def Outcome.cellOr : Outcome → Cell → Cell
  | .merged c, _ => c
  | .conflict, d => d

def Outcome.isConflict : Outcome → Bool
  | .merged _ => false
  | .conflict => true

/-- An entity's row: each field aspect's cell. -/
abbrev Row := Nat → Cell

/-- The caller's resolutions, one optional side per field aspect. -/
abbrev Resolutions := Nat → Option Side

/-- `res` with field `f`'s resolution set to `side`. -/
def resolveField (res : Resolutions) (f : Nat) (side : Option Side) : Resolutions :=
  fun g => if g = f then side else res g

def outcomes (res : Resolutions) (b t s : Row) : Nat → Outcome :=
  fun f => mergeField (res f) (b f) (t f) (s f)

/-- The merge of one entity's `fields`: refused on any unresolved conflict. -/
def mergeRow (res : Resolutions) (fields : List Nat) (b t s : Row) : Option Row :=
  let o := outcomes res b t s
  if fields.all (fun f => !(o f).isConflict) then some (fun f => (o f).cellOr (t f)) else none

/-! Per-field exactness. -/

theorem merged_of_not_conflict {o : Outcome} (d : Cell) (h : o.isConflict = false) :
    o = .merged (o.cellOr d) := by
  cases o <;> simp_all [Outcome.isConflict, Outcome.cellOr]

/-- **Exactness.** A merged row holds, in every field, that field's own
three-way result under its own resolution. -/
theorem merge_row_exact {res : Resolutions} {fields : List Nat} {b t s m : Row}
    (h : mergeRow res fields b t s = some m) :
    ∀ f ∈ fields, mergeField (res f) (b f) (t f) (s f) = .merged (m f) := by
  intro f hf
  unfold mergeRow at h
  dsimp only at h
  split at h
  · rename_i hall
    injection h with h
    subst h
    have := List.all_eq_true.mp hall f hf
    simp only [Bool.not_eq_true'] at this
    exact merged_of_not_conflict (t f) this
  · simp at h

/-- **Refusal.** A row is refused exactly when one of its fields is an
unresolved conflict. -/
theorem merge_row_refused {res : Resolutions} {fields : List Nat} {b t s : Row} :
    mergeRow res fields b t s = none ↔
      ∃ f ∈ fields, mergeField (res f) (b f) (t f) (s f) = .conflict := by
  unfold mergeRow
  dsimp only
  split
  · rename_i hall
    simp only [reduceCtorEq, false_iff, not_exists, not_and]
    intro f hf hc
    have := List.all_eq_true.mp hall f hf
    simp [outcomes, hc, Outcome.isConflict] at this
  · rename_i hall
    simp only [true_iff]
    rw [List.all_eq_true] at hall
    obtain ⟨f, hc⟩ := Classical.not_forall.mp hall
    obtain ⟨hf, hc⟩ := Classical.not_imp.mp hc
    refine ⟨f, hf, ?_⟩
    cases ho : outcomes res b t s f with
    | merged c => simp [ho, Outcome.isConflict] at hc
    | conflict => exact ho

/-- **Per-field resolution.** Resolving `f1` by any side, or not at all,
leaves every sibling at its own result under its own resolution. -/
theorem sibling_ignores_resolution (res : Resolutions) (f1 : Nat) (side : Option Side)
    {fields : List Nat} {b t s m : Row}
    (h : mergeRow (resolveField res f1 side) fields b t s = some m) :
    ∀ f2 ∈ fields, f2 ≠ f1 → mergeField (res f2) (b f2) (t f2) (s f2) = .merged (m f2) := by
  intro f2 hf ne
  have := merge_row_exact h f2 hf
  simpa [resolveField, ne] using this

theorem field_of_source_unchanged (side : Option Side) {b t s : Cell} (h : b = s) :
    mergeField side b t s = .merged t := by
  simp [mergeField, threeWay, h]

theorem field_of_target_unchanged (side : Option Side) {b t s : Cell} (h : b = t) :
    mergeField side b t s = .merged s := by
  by_cases hs : b = s
  · subst h; subst hs; simp [mergeField, threeWay]
  · unfold mergeField threeWay
    rw [ite_eq_right hs, ite_eq_left h]

/-- **A clean one-sided edit survives** every merged row, whatever any
field's resolution, the sibling's included, says. -/
theorem clean_edit_survives {res : Resolutions} {fields : List Nat} {b t s m : Row}
    (h : mergeRow res fields b t s = some m) :
    ∀ f ∈ fields, (b f = s f → m f = t f) ∧ (b f = t f → m f = s f) := by
  intro f hf
  have hm := merge_row_exact h f hf
  refine ⟨fun hs => ?_, fun ht => ?_⟩
  · rw [field_of_source_unchanged _ hs] at hm
    injection hm with hm
    exact hm.symm
  · rw [field_of_target_unchanged _ ht] at hm
    injection hm with hm
    exact hm.symm

/-! Absent is not Clear. -/

/-- A side is Absent only where the base is: fields are only ever cleared. -/
def Reachable (b t s : Cell) : Prop := (t = .absent → b = .absent) ∧ (s = .absent → b = .absent)

/-- **No collapse.** On a reachable row a merged Absent means neither side
holds an atom: a Clear on either side never merges to Absent. -/
theorem absent_only_from_absent {side : Option Side} {b t s : Cell} (r : Reachable b t s)
    (h : mergeField side b t s = .merged .absent) : t = .absent ∧ s = .absent := by
  obtain ⟨rt, rs⟩ := r
  unfold mergeField threeWay at h
  by_cases h1 : b = s
  · rw [ite_eq_left h1] at h
    injection h with h
    subst h
    exact ⟨rfl, h1 ▸ rt rfl⟩
  · rw [ite_eq_right h1] at h
    by_cases h2 : b = t
    · rw [ite_eq_left h2] at h
      injection h with h
      subst h
      exact ⟨h2 ▸ rs rfl, rfl⟩
    · rw [ite_eq_right h2] at h
      by_cases h3 : t = s
      · rw [ite_eq_left h3] at h
        injection h with h
        subst h
        exact ⟨rfl, h3.symm⟩
      · rw [ite_eq_right h3] at h
        cases side with
        | none => simp at h
        | some sd =>
          cases sd <;> simp only [pick, Outcome.merged.injEq] at h
          · exact absurd ((rt h).trans h.symm) h2
          · exact absurd ((rs h).trans h.symm) h1

/-- **Clear survives** against an untouched other side. -/
theorem clear_survives (side : Option Side) {b t s : Cell}
    (h : (b = t ∧ s = .clear) ∨ (b = s ∧ t = .clear)) :
    mergeField side b t s = .merged .clear := by
  rcases h with ⟨ht, hs⟩ | ⟨hs, ht⟩
  · rw [field_of_target_unchanged _ ht, hs]
  · rw [field_of_source_unchanged _ hs, ht]

/-! The merge's per-key write. -/

/-- A key's version: the stamp of the commit that wrote it and its cell. -/
structure Atom where
  stamp : Nat
  cell : Cell
  deriving DecidableEq, Repr

/-- The atom a write of cell `c` at stamp `σ` leaves. Absent is no atom;
Clear is a tombstone atom like any other cell. -/
def store : Cell → Nat → Option Atom
  | .absent, _ => none
  | c, σ => some ⟨σ, c⟩

def cellOf : Option Atom → Cell
  | some a => a.cell
  | none => .absent

/-- The source kept the base's version: both hold an atom with one stamp. -/
def unchanged : Option Atom → Option Atom → Bool
  | some b, some s => decide (b.stamp = s.stamp)
  | _, _ => false

/-- When a merged key keeps the target's atom unwritten, given the base,
target and source atoms and the merged cell. -/
abbrev KeepRule := Option Atom → Option Atom → Option Atom → Cell → Bool

/-- Keep the target's atom only when the merged cell is the target's and
the source holds the same atom or kept the base's stamp. -/
def keepTarget : KeepRule := fun base t src m =>
  decide (m = cellOf t) && (decide (t = src) || unchanged base src)

/-- One merged key: the target's atom kept, or the merged cell written at
the merge commit's stamp `σ`. `law` merges the base, target and source
cells (ThreeWay with resolutions, or any other aspect law). -/
def mergedAtom (keep : KeepRule) (σ : Nat) (law : Cell → Cell → Cell → Cell)
    (base t src : Option Atom) : Option Atom :=
  let m := law (cellOf base) (cellOf t) (cellOf src)
  if keep base t src m then t else store m σ

theorem store_reads (c : Cell) (σ : Nat) : cellOf (store c σ) = c := by
  cases c <;> rfl

theorem store_some {c : Cell} {σ : Nat} {a : Atom} (h : store c σ = some a) :
    a.stamp = σ ∧ a.cell = c := by
  cases c <;> simp [store] at h <;> subst h <;> exact ⟨rfl, rfl⟩

/-- **The write reads back the merged cell**, Clear included. -/
theorem merged_atom_reads (σ : Nat) (law : Cell → Cell → Cell → Cell) (base t src : Option Atom) :
    cellOf (mergedAtom keepTarget σ law base t src) =
      law (cellOf base) (cellOf t) (cellOf src) := by
  unfold mergedAtom
  dsimp only
  split
  · rename_i hk
    simp only [keepTarget, Bool.and_eq_true, decide_eq_true_eq] at hk
    exact (by simp_all : law (cellOf base) (cellOf t) (cellOf src) = cellOf t).symm
  · exact store_reads _ σ

/-! The conformance vector: two ThreeWay fields `1` and `2` of one entity;
field 1's conflicts resolve by source, field 2's stay unresolved. Base
atoms are stamped 1, a changed target atom 2, a changed source atom 3, and
the merge writes at 4. -/

def decodeCell : Nat → Cell
  | 0 => .absent
  | 1 => .clear
  | n => .present n

def encodeCell : Cell → Nat
  | .absent => 0
  | .clear => 1
  | .present v => v

def pairRow (x y : Nat) : Row := fun f =>
  if f = 1 then decodeCell x else if f = 2 then decodeCell y else .absent

def vectorRes : Resolutions := fun f => if f = 1 then some .source else none

/-- ThreeWay under one field's resolution, as a total law. -/
def resolvedLaw (side : Option Side) : Cell → Cell → Cell → Cell :=
  fun b t s => (mergeField side b t s).cellOr t

/-- A side's atom: the base's own atom when unchanged, else a fresh one. -/
def sideAtom (b x : Cell) (σ : Nat) : Option Atom := if x = b then store b 1 else store x σ

/-- What the merge's write of field `f` reads back. -/
def stored (f : Nat) (b t s : Row) : Nat :=
  encodeCell (cellOf (mergedAtom keepTarget 4 (resolvedLaw (vectorRes f)) (store (b f) 1)
    (sideAtom (b f) (t f) 2) (sideAtom (b f) (s f) 3)))

def conflictBit (b t s : Cell) : Nat := if threeWay b t s = .conflict then 1 else 0

def reachableBit (b x : Nat) : Bool := x != 0 || b == 0

/-- Each row: `[b1, b2, t1, t2, s1, s2, m1, m2, c1, c2]`; a refused merge
lists `m1 = m2 = 0`. -/
def mergeRowCheck : List Nat → Bool
  | [b1, b2, t1, t2, s1, s2, m1, m2, c1, c2] =>
    let b := pairRow b1 b2
    let t := pairRow t1 t2
    let s := pairRow s1 s2
    reachableBit b1 t1 && reachableBit b1 s1 && reachableBit b2 t2 && reachableBit b2 s2 &&
    conflictBit (b 1) (t 1) (s 1) == c1 && conflictBit (b 2) (t 2) (s 2) == c2 &&
    match mergeRow vectorRes [1, 2] b t s with
    | none => c2 == 1 && m1 == 0 && m2 == 0
    | some m => c2 == 0 && encodeCell (m 1) == m1 && encodeCell (m 2) == m2 &&
        stored 1 b t s == m1 && stored 2 b t s == m2
  | _ => false

def rowsWithin (width : Nat) : Nat → List Nat → List (List Nat)
  | 0, _ => []
  | fuel + 1, flat =>
    if flat.isEmpty then [] else flat.take width :: rowsWithin width fuel (flat.drop width)

def rows (width : Nat) (flat : List Nat) : List (List Nat) :=
  rowsWithin width flat.length flat

def mergeVector : Array Nat :=
  #[5, 6, 7, 6, 5, 6, 7, 6, 0, 0,
    5, 6, 5, 6, 7, 6, 7, 6, 0, 0,
    5, 6, 5, 8, 5, 6, 5, 8, 0, 0,
    5, 6, 5, 6, 5, 8, 5, 8, 0, 0,
    5, 6, 9, 8, 9, 8, 9, 8, 0, 0,
    5, 6, 7, 8, 9, 6, 9, 8, 1, 0,
    5, 6, 7, 6, 9, 8, 9, 8, 1, 0,
    5, 6, 1, 6, 5, 6, 1, 6, 0, 0,
    5, 6, 5, 6, 5, 1, 5, 1, 0, 0,
    0, 6, 1, 6, 7, 6, 7, 6, 1, 0,
    0, 6, 1, 6, 0, 6, 1, 6, 0, 0,
    5, 6, 1, 6, 1, 6, 1, 6, 0, 0,
    5, 6, 5, 7, 5, 8, 0, 0, 0, 1,
    5, 0, 5, 1, 5, 9, 0, 0, 0, 1,
    5, 6, 7, 6, 1, 6, 1, 6, 1, 0,
    5, 6, 7, 7, 9, 8, 0, 0, 1, 1,
    0, 0, 0, 4, 0, 0, 0, 4, 0, 0,
    5, 6, 5, 6, 5, 6, 5, 6, 0, 0]

theorem merge_vector_conforms : (rows 10 mergeVector.toList).all mergeRowCheck = true := by
  decide +kernel

end FieldMerge
