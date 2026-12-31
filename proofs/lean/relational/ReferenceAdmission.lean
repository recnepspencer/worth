/- Assumptions & Code-Path Map
System guarantees: address_round_trip, accepted_canonical, edit_pair, closed,
union_table. The descriptor is the finite expansion of the declaration
graph after revisits have been removed. Type resolution and graph extraction
are Rust obligations, not assumptions that fields have passed admission.
crates/worth-query-decl/src/field/admission.rs classifies scalars, labels,
references and sequences. crates/worth-macros/src/codec.rs folds records.
crates/worth-query-decl/src/program/structural.rs Closure::visit checks
every imported member. crates/worth-value/src/codec/column.rs combines
reference flags.
crates/worth-query-host/tests/suite/stockroom/structural_labels.rs::descriptor_vectors_cover_imported_children
replays both vectors via FieldDecl and ProgramDecl. structural_stored_blob
and structural_text_alias exercise the negative Rust type boundary.
Mutants skip optional contents, record members, imported children or
unknown absorption. Native code's interpretation of integers is unmodeled.
Modeled Rust paths: crates/worth-macros/src/key.rs emits header and frames.
crates/worth-query-decl/src/key.rs admits canonical bytes for a known key.
crates/worth-relational/src/commit/tx_graph.rs follow_bound_field removes
the old incidence and adds the selected target in both directions.
Assumptions: Nat models a byte at codec boundaries. UTF-8 name, u16 version
and part count come from a fixed declaration. Each part is an admitted
column, and the complete address fits InlineBytes. Edits start consistent
and have passed authorization. Incidences are for one relation and source.
Rust witnesses: crates/worth-query-host/tests/suite/keyed_outputs/reference_keys.rs
(layout_vector_matches_the_admitted_key_and_rejects_corruption, small_keys_are_distinct) and
crates/worth-query-host/tests/suite/stock_movement/link_edits.rs
(edit_vector_matches_source_field_and_both_directions_through_deletion).
Unmodeled Rust paths: nested column codecs, access, batch resolution and persistence.
-/
import Std
namespace ReferenceAdmission

abbrev Bytes := List Nat
def frame (xs : Bytes) : Bytes :=
  let n := xs.length
  [n % 256, n / 256 % 256, n / 65536 % 256, n / 16777216 % 256] ++ xs

def header (name : Bytes) (v : Nat) : Bytes :=
  [1] ++ frame name ++ [v % 256, v / 256 % 256]

def encode (name : Bytes) (v : Nat) (parts : List Bytes) : Bytes :=
  header name v ++ parts.flatMap frame

def headerMatches (wire expected : Bytes) : Bool :=
  decide (wire.take expected.length = expected)

def fits (n : Nat) (rest : Bytes) : Bool := decide (n ≤ rest.length)
def atEnd (rest : Bytes) : Bool := rest.isEmpty

def readLength (a b c d : Nat) : Nat :=
  a + 256*b + 65536*c + 16777216*d

def parse : Nat → Bytes → Option (List Bytes)
  | 0, rest => if atEnd rest then some [] else none
  | k+1, a::b::c::d::rest =>
    let n := readLength a b c d
    if a < 256 ∧ b < 256 ∧ c < 256 ∧ d < 256 ∧ fits n rest then
      ((rest.take n) :: ·) <$> parse k (rest.drop n)
    else none
  | _, _ => none

def decode (name : Bytes) (v count : Nat) (wire : Bytes) : Option (List Bytes) :=
  let expected := header name v
  if headerMatches wire expected then parse count (wire.drop expected.length) else none

theorem parse_frames (ps : List Bytes) (h : ∀ p ∈ ps, p.length < 4294967296) :
    parse ps.length (ps.flatMap frame) = some ps := by
  induction ps with
  | nil => rfl
  | cons p ps ih =>
    have bound := h p (by simp)
    have len : p.length % 256 + 256*(p.length/256%256) +
        65536*(p.length/65536%256) + 16777216*(p.length/16777216%256) = p.length := by omega
    have recOk := ih (by intro q hq; exact h q (by simp [hq]))
    rw [List.length_cons, List.flatMap_cons]
    unfold frame at *
    simp [parse, readLength, len, fits, Nat.mod_lt _ (by decide : 0 < 256)]
    assumption

theorem address_round_trip (name : Bytes) (v : Nat) (ps : List Bytes)
    (h : ∀ p ∈ ps, p.length < 4294967296) :
    decode name v ps.length (encode name v ps) = some ps := by
  simp [decode, headerMatches, encode, parse_frames ps h]

theorem accepted_canonical (name : Bytes) (v k : Nat) (wire : Bytes) (ps : List Bytes)
    (h : decode name v k wire = some ps) : encode name v ps = wire := by
  simp only [decode, headerMatches, decide_eq_true_eq] at h
  split at h
  · rename_i head
    have prefixOk : wire.take (header name v).length = header name v := by grind
    unfold encode
    rw [parse_canonical _ _ _ h]
    exact (congrArg (· ++ wire.drop (header name v).length) prefixOk.symm).trans
      (List.take_append_drop _ _)
  · contradiction
where
  parse_canonical (k : Nat) (wire : Bytes) (ps : List Bytes)
      (h : parse k wire = some ps) : ps.flatMap frame = wire := by
    induction k generalizing wire ps with
    | zero =>
      simp [parse, atEnd] at h
      grind
    | succ k ih =>
      match wire with
      | [] | [_] | [_,_] | [_,_,_] => simp [parse] at h
      | a::b::c::d::rest =>
        let n := readLength a b c d
        simp only [parse, fits, decide_eq_true_eq] at h
        split at h
        · rename_i bounds
          simp only [Functor.map, Option.map_eq_some_iff] at h
          obtain ⟨tail, ht, rfl⟩ := h
          have len : (rest.take n).length = n := by
            rw [List.length_take]
            unfold n readLength at *
            omega
          have prefixEq : frame (rest.take n) = [a,b,c,d] ++ rest.take n := by
            unfold frame
            rw [len]
            dsimp [n, readLength]
            simp only [List.cons.injEq, and_true]
            repeat' first | constructor | omega
          rw [List.flatMap_cons, prefixEq, ih _ _ ht, List.append_assoc, List.take_append_drop]
          rfl
        · contradiction

abbrev Incidence := Nat → Bool
def paired (field : Option Nat) (f r : Incidence) : Prop :=
  ∀ t, (f t = true ↔ field = some t) ∧ (r t = true ↔ field = some t)
def edit (old next : Option Nat) (edges : Incidence) : Incidence :=
  fun t => (edges t && decide (old ≠ some t)) || decide (next = some t)

def writePair (old next : Option Nat) (f r : Incidence) : Incidence × Incidence :=
  (edit old next f, edit old next r)

theorem edit_pair (old next : Option Nat) (f r : Incidence) (h : paired old f r) :
    paired next (writePair old next f r).1 (writePair old next f r).2 := by
  intro t
  simp [writePair, edit, (h t).1, (h t).2]

-- 1 and 2 select bins, 0 clears, 3 deletes the source on a branch.
-- Each observation gives source presence, field, forward and reverse masks.
def mask (edges : Incidence) : Nat :=
  (if edges 1 then 1 else 0) + (if edges 2 then 2 else 0)

def trace (old : Option Nat) (f r : Incidence) : List Nat → List Nat
  | [] => []
  | op::ops =>
    let next := if op = 0 ∨ op = 3 then none else some op
    let pair := writePair old next f r
    [if op = 3 then 0 else 1, next.getD 0, mask pair.1, mask pair.2] ++
      trace next pair.1 pair.2 ops

def editScript : List Nat := [1,2,0,1,3]
def editVector : List Nat := [1,1,1,1, 1,2,2,2, 1,0,0,0, 1,1,1,1, 0,0,0,0]
theorem edits : trace none (fun _ => false) (fun _ => false) editScript = editVector := by decide

def layoutVector : List Nat := [1,3,0,0,0,120,46,121,2,1,9,0,0,0,182,87,50,94,24,144,120,237,7]
theorem layout : encode [120,46,121] 258 [[182,87,50,94,24,144,120,237,7]] = layoutVector := by decide

inductive Refs where
  | empty | entities | names | both | unknown
  deriving DecidableEq, Repr

def union : Refs → Refs → Refs
  | .unknown, _ | _, .unknown => .unknown
  | .empty, y => y
  | x, .empty => x
  | .entities, .entities => .entities
  | .names, .names => .names
  | _, _ => .both

def flags : List Refs := [.empty, .entities, .names, .both, .unknown]
def unionVector : List Nat := [0,1,2,3,4, 1,1,3,3,4, 2,3,2,3,4, 3,3,3,3,4, 4,4,4,4,4]

def code : Refs → Nat
  | .empty => 0
  | .entities => 1
  | .names => 2
  | .both => 3
  | .unknown => 4

theorem union_table : (flags.flatMap fun x => flags.map fun y => code (union x y)) = unionVector := by decide

inductive Descriptor where
  | scalar | label | bound | opaque | unbound
  | optional (inner : Descriptor)
  | sequence (bytes : Bool) (inner : Descriptor)
  | record (first rest : Descriptor)
  | member (structural : Bool) (fields children : Descriptor)

def accepts : Descriptor → Bool
  | .scalar | .label | .bound => true
  | .opaque | .unbound => false
  | .optional x => accepts x
  | .sequence bytes x => !bytes && accepts x
  | .record x y => accepts x && accepts y
  | .member profile fields children => profile && accepts fields && accepts children

/-- An escape has a concrete path to an opaque leaf, unbound slot,
byte collection or ordinary class member. -/
def escape : Descriptor → Prop
  | .scalar | .label | .bound => False
  | .opaque | .unbound => True
  | .optional x => escape x
  | .sequence bytes x => bytes = true ∨ escape x
  | .record x y => escape x ∨ escape y
  | .member profile fields children => profile = false ∨ escape fields ∨ escape children

theorem closed (d : Descriptor) : accepts d = true ↔ ¬ escape d := by
  induction d <;> simp_all [accepts, escape, not_or, Bool.not_eq_false, and_assoc]

def imported (profile : Bool) (note : Descriptor) : Descriptor :=
  .member true .label (.member profile (.record .bound (.optional note)) .scalar)

def admissionVector : List Bool := [true,false,false,false,false,true]
theorem admissions : [accepts (imported true .label), accepts (imported true .opaque),
  accepts (imported false .scalar), accepts (imported true .unbound),
  accepts (imported true (.sequence true .scalar)),
  accepts (imported true (.sequence false .scalar))] = admissionVector := by decide

end ReferenceAdmission
