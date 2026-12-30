/- Assumptions & Code-Path Map
System guarantees: address_round_trip, accepted_canonical, edit_pair.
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
crates/worth-query-host/tests/suite/stock_movement.rs (destination_changes_once).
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

def parse : Nat → Bytes → Option (List Bytes)
  | 0, [] => some []
  | k+1, a::b::c::d::rest =>
    let n := a + 256*b + 65536*c + 16777216*d
    ((rest.take n) :: ·) <$> parse k (rest.drop n)
  | _, _ => none

def decode (name : Bytes) (v count : Nat) (wire : Bytes) : Option (List Bytes) := do
  let parts ← parse count (wire.drop (header name v).length)
  if encode name v parts = wire then some parts else none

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
    simp [parse, len]
    exact recOk

theorem address_round_trip (name : Bytes) (v : Nat) (ps : List Bytes)
    (h : ∀ p ∈ ps, p.length < 4294967296) :
    decode name v ps.length (encode name v ps) = some ps := by
  simp [decode, encode, parse_frames ps h]

theorem accepted_canonical (name : Bytes) (v k : Nat) (wire : Bytes) (ps : List Bytes)
    (h : decode name v k wire = some ps) : encode name v ps = wire := by
  unfold decode at h
  cases hp : parse k (wire.drop (header name v).length) with
  | none => simp [hp] at h
  | some parts =>
    by_cases eq : encode name v parts = wire
    · simp [hp, eq] at h
      exact h ▸ eq
    · simp [hp, eq] at h

abbrev Incidence := Nat → Prop
def paired (field : Option Nat) (f r : Incidence) : Prop :=
  ∀ t, (f t ↔ field = some t) ∧ (r t ↔ field = some t)
def edit (old next : Option Nat) (edges : Incidence) : Incidence :=
  fun t => (edges t ∧ old ≠ some t) ∨ next = some t

def writePair (old next : Option Nat) (f r : Incidence) : Incidence × Incidence :=
  (edit old next f, edit old next r)

theorem edit_pair (old next : Option Nat) (f r : Incidence) (h : paired old f r) :
    paired next (writePair old next f r).1 (writePair old next f r).2 := by
  intro t
  simp [writePair, edit, (h t).1, (h t).2]

def layoutVector : List Nat := [1,3,0,0,0,120,46,121,2,1,9,0,0,0,182,87,50,94,24,144,120,237,7]
theorem layout : encode [120,46,121] 258 [[182,87,50,94,24,144,120,237,7]] = layoutVector := by decide
end ReferenceAdmission
