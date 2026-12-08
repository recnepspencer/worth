/-
Route reservation splices the canonical artifact's shared field values from
the Original root payload instead of serializing the envelope a second time.

Mirrors
  crates/worth-relational-branch/src/history/data/canonical_commit_envelope/
    payload_encoding/field_splice.rs
      `SpanRecorder::{tuple, owned, shared}`     -> `record`
      `WireSplice::{map, owned, shared}`         -> `splice`, `spliceMap`
    payload_encoding.rs
      `write_authoritative_artifact_spliced`     -> `spliceMap`
  crates/worth-relational-durability/src/durability/canonical_commit_artifact/
    prepared_payload.rs  `capture` owner check   -> `capture`

MessagePack writes a tuple as a header followed by its elements, and a named
struct as a header followed by `key, value` pairs. No value's bytes depend on
where they are written, so a value is modelled by the exact bytes `rmp_serde`
writes for it. The v4 tuple writer (`record`) appends each element and records
`[start, end)` for every shared value; the artifact writer (`splice`) writes
each key and then either the slice its span names (shared) or the value's own
bytes (owned). The reference is the single-pass serializer: the header and
every `key ++ value`.

  * `record_sound`: every shared value of a tuple whose shared fields are
    distinct is recoverable from its recorded span, whatever bytes precede
    or follow the tuple;
  * `splice_eq_reference`: if every shared slot's span holds that slot's
    value bytes, the spliced map is exactly the reference map;
  * `splice_of_recorded`: composing the two, the map spliced from a recorded
    tuple equals the reference whenever both carry the same field values
    (they are projections of one immutable envelope);
  * `splice_missing_span`: a slot whose span was never recorded refuses;
  * `capture_refuses_foreign`: evidence for another envelope refuses;
  * `spliceM_steps`: splicing charges one step per shared slot and the
    serialization of owned values only, so its cost is independent of the
    shared value bytes it copies (`spliceM_steps_ignore_shared_bytes`);
  * conformance vectors replayed by the Rust test
    `field_splice_matches_lean_conformance_vectors`, and mutant kills for a
    recorder that records the end offset and a splice that reads a
    neighbouring field's span.
-/

-- proof-mirror: crates/worth-relational-branch/src/history/data/canonical_commit_envelope/payload_encoding/field_splice.rs:54-63 sha256:3f29ff97ae01c9ead0c066f37c4e94f1ff38be629bed877459ca1394d7ff0481
-- proof-mirror: crates/worth-relational-branch/src/history/data/canonical_commit_envelope/payload_encoding/field_splice.rs:92-104 sha256:aaf80b0771b10698caa300e6aaf646431cf91b29efa69fbb1ee309e4b47d28a3
-- proof-mirror: crates/worth-relational-branch/src/history/data/canonical_commit_envelope/payload_encoding/field_splice.rs:71-79 sha256:0061f41fb00a4d9e1224f786576abc7c0d0ff662aa59b22fceef784445b45d23
-- proof-mirror: crates/worth-relational-branch/src/history/data/canonical_commit_envelope/payload_encoding/field_splice.rs:106-140 sha256:f8ea73c83e1d3cf9bfe9f2c19a9a149d3fd1ef4beb2a3c3abc7fe5823b65f149
-- proof-mirror: crates/worth-relational-branch/src/history/data/canonical_commit_envelope/payload_encoding/field_splice.rs:174-215 sha256:63b1c136310508de90f344e35f5abe7d70bde558291af2bd89905e803b7ee29d
-- proof-mirror: crates/worth-relational-branch/src/history/data/canonical_commit_envelope/payload_encoding.rs:130-147 sha256:15914182c999610546c206c0028d16c126bd66e8e2a1dd12aca953275f760279
-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/prepared_payload.rs:39-52 sha256:07f80ed029cda4cccb1565b020ef3fbaaba8db1b622d135d8c681cf7a321dec0
namespace PayloadFieldSplice

abbrev Bytes := List Nat
abbrev Spans := Nat → Option (Nat × Nat)

/-- An element of the v4 tuple: framing or an owned value (`frame`), or a
shared value tagged with its `PayloadField` index. -/
inductive TupleElem where
  | frame (bytes : Bytes)
  | shared (field : Nat) (bytes : Bytes)

def TupleElem.fields : List TupleElem → List Nat
  | [] => []
  | .frame _ :: es => TupleElem.fields es
  | .shared f _ :: es => f :: TupleElem.fields es

def update (s : Spans) (f : Nat) (v : Nat × Nat) : Spans :=
  fun g => if g = f then some v else s g

/-- `SpanRecorder`: append each element at `pos`, recording shared spans. -/
def record : List TupleElem → Nat → Spans → Bytes × Spans
  | [], _, s => ([], s)
  | .frame b :: es, pos, s =>
    let r := record es (pos + b.length) s
    (b ++ r.1, r.2)
  | .shared f b :: es, pos, s =>
    let r := record es (pos + b.length) (update s f (pos, pos + b.length))
    (b ++ r.1, r.2)

/-- `payload.get(start..end)`. -/
def slice (p : Bytes) (s e : Nat) : Option Bytes :=
  if s ≤ e ∧ e ≤ p.length then some ((p.drop s).take (e - s)) else none

/-- An artifact map slot: key bytes and the reference bytes of its value. -/
inductive WireSlot where
  | owned (key bytes : Bytes)
  | shared (key : Bytes) (field : Nat) (bytes : Bytes)

def slotBytes : WireSlot → Bytes
  | .owned k b => k ++ b
  | .shared k _ b => k ++ b

/-- The single-pass serializer: header, then every `key ++ value`. -/
def reference (header : Bytes) (slots : List WireSlot) : Bytes :=
  header ++ (slots.map slotBytes).flatten

/-- `WireSplice`: shared values come from `payload` at their spans. -/
def splice (p : Bytes) (spans : Spans) : List WireSlot → Option Bytes
  | [] => some []
  | .owned k b :: rest => (splice p spans rest).map (fun r => k ++ b ++ r)
  | .shared k f _ :: rest =>
    match spans f with
    | none => none
    | some (s, e) =>
      match slice p s e, splice p spans rest with
      | some v, some r => some (k ++ v ++ r)
      | _, _ => none

def spliceMap (header p : Bytes) (spans : Spans) (slots : List WireSlot) : Option Bytes :=
  (splice p spans slots).map (header ++ ·)

/-! ## Recording -/

theorem slice_middle (pre b post : Bytes) :
    slice (pre ++ b ++ post) pre.length (pre.length + b.length) = some b := by
  simp [slice]

theorem record_preserves (es : List TupleElem) (pos : Nat) (s : Spans) (f : Nat)
    (h : f ∉ TupleElem.fields es) : (record es pos s).2 f = s f := by
  induction es generalizing pos s with
  | nil => rfl
  | cons e es ih =>
    cases e with
    | frame b =>
      simp only [TupleElem.fields] at h
      simp only [record]
      exact ih _ _ h
    | shared g b =>
      simp only [TupleElem.fields, List.mem_cons, not_or] at h
      simp only [record]
      rw [ih _ _ h.2]
      simp [update, h.1]

theorem record_sound (es : List TupleElem) (pre post : Bytes) (s : Spans)
    (hnd : (TupleElem.fields es).Nodup) (f : Nat) (b : Bytes)
    (hmem : TupleElem.shared f b ∈ es) :
    ∃ st en, (record es pre.length s).2 f = some (st, en) ∧
      slice (pre ++ (record es pre.length s).1 ++ post) st en = some b := by
  induction es generalizing pre s with
  | nil => cases hmem
  | cons e es ih =>
    cases e with
    | frame b' =>
      simp only [TupleElem.fields] at hnd
      have hm : TupleElem.shared f b ∈ es := by
        rcases List.mem_cons.mp hmem with h | h
        · cases h
        · exact h
      obtain ⟨st, en, h1, h2⟩ := ih (pre ++ b') s hnd hm
      refine ⟨st, en, ?_, ?_⟩
      · simpa [record] using h1
      · simpa [record, List.append_assoc] using h2
    | shared g b' =>
      simp only [TupleElem.fields, List.nodup_cons] at hnd
      rcases List.mem_cons.mp hmem with h | h
      · cases h
        refine ⟨pre.length, pre.length + b.length, ?_, ?_⟩
        · simp only [record]
          rw [record_preserves _ _ _ _ hnd.1]
          simp [update]
        · simp only [record]
          have := slice_middle pre b ((record es (pre.length + b.length)
            (update s f (pre.length, pre.length + b.length))).1 ++ post)
          simpa [List.append_assoc] using this
      · obtain ⟨st, en, h1, h2⟩ := ih (pre ++ b') (update s g (pre.length, pre.length + b'.length)) hnd.2 h
        refine ⟨st, en, ?_, ?_⟩
        · simpa [record] using h1
        · simpa [record, List.append_assoc] using h2

/-! ## Splicing -/

theorem splice_eq_reference (header p : Bytes) (spans : Spans) (slots : List WireSlot)
    (h : ∀ k f b, WireSlot.shared k f b ∈ slots →
      ∃ st en, spans f = some (st, en) ∧ slice p st en = some b) :
    spliceMap header p spans slots = some (reference header slots) := by
  unfold spliceMap reference
  suffices hs : splice p spans slots = some (slots.map slotBytes).flatten by simp [hs]
  induction slots with
  | nil => rfl
  | cons slot rest ih =>
    have hrest : ∀ k f b, WireSlot.shared k f b ∈ rest →
        ∃ st en, spans f = some (st, en) ∧ slice p st en = some b :=
      fun k f b hm => h k f b (List.mem_cons_of_mem _ hm)
    cases slot with
    | owned k b => simp [splice, ih hrest, slotBytes, List.append_assoc]
    | shared k f b =>
      obtain ⟨st, en, h1, h2⟩ := h k f b (List.mem_cons_self ..)
      simp [splice, h1, h2, ih hrest, slotBytes, List.append_assoc]

theorem splice_of_recorded (header : Bytes) (es : List TupleElem) (s : Spans)
    (slots : List WireSlot) (hnd : (TupleElem.fields es).Nodup)
    (hshared : ∀ k f b, WireSlot.shared k f b ∈ slots → TupleElem.shared f b ∈ es) :
    spliceMap header (record es 0 s).1 (record es 0 s).2 slots = some (reference header slots) := by
  apply splice_eq_reference
  intro k f b hm
  have := record_sound es [] [] s hnd f b (hshared k f b hm)
  simpa using this

theorem splice_missing_span (p : Bytes) (spans : Spans) (slots : List WireSlot)
    (k : Bytes) (f : Nat) (b : Bytes) (hm : WireSlot.shared k f b ∈ slots)
    (hn : spans f = none) : splice p spans slots = none := by
  induction slots with
  | nil => cases hm
  | cons slot rest ih =>
    rcases List.mem_cons.mp hm with h | h
    · subst h; simp [splice, hn]
    · have := ih h
      cases slot with
      | owned k' b' => simp [splice, this]
      | shared k' f' b' =>
        simp only [splice]
        split
        · rfl
        · split <;> simp_all

/-! ## Owner check (`capture`) -/

/-- `capture` splices only from evidence prepared for this envelope. -/
def capture (evidenceOwner publicationOwner : Nat) (spliced : Bytes) : Option Bytes :=
  if evidenceOwner = publicationOwner then some spliced else none

theorem capture_refuses_foreign (e o : Nat) (b : Bytes) (h : e ≠ o) : capture e o b = none := by
  simp [capture, h]

theorem capture_owner (o : Nat) (b : Bytes) : capture o o b = some b := by
  simp [capture]

/-! ## Step bound -/

structure TimeM (α : Type) where
  val : α
  steps : Nat

def ownedCost : List WireSlot → Nat
  | [] => 0
  | .owned _ b :: rest => 1 + b.length + ownedCost rest
  | .shared _ _ _ :: rest => ownedCost rest

def sharedCount : List WireSlot → Nat
  | [] => 0
  | .owned _ _ :: rest => sharedCount rest
  | .shared _ _ _ :: rest => 1 + sharedCount rest

/-- `splice` charging serialization for owned values and one step per
shared slot (its span lookup and copy). -/
def spliceM (p : Bytes) (spans : Spans) (slots : List WireSlot) : TimeM (Option Bytes) :=
  ⟨splice p spans slots, ownedCost slots + sharedCount slots⟩

theorem spliceM_val (p : Bytes) (spans : Spans) (slots : List WireSlot) :
    (spliceM p spans slots).val = splice p spans slots := rfl

theorem spliceM_steps (p : Bytes) (spans : Spans) (slots : List WireSlot) :
    (spliceM p spans slots).steps ≤ ownedCost slots + slots.length := by
  have : sharedCount slots ≤ slots.length := by
    induction slots with
    | nil => simp [sharedCount]
    | cons s rest ih => cases s <;> simp [sharedCount] <;> omega
  simp [spliceM]; omega

/-- Replacing a shared slot's value bytes (however large) changes no step. -/
def eraseShared : List WireSlot → List WireSlot
  | [] => []
  | .owned k b :: rest => .owned k b :: eraseShared rest
  | .shared k f _ :: rest => .shared k f [] :: eraseShared rest

theorem spliceM_steps_ignore_shared_bytes (p : Bytes) (spans : Spans) (slots : List WireSlot) :
    (spliceM p spans slots).steps = (spliceM p spans (eraseShared slots)).steps := by
  simp only [spliceM]
  induction slots with
  | nil => rfl
  | cons s rest ih => cases s <;> simp [ownedCost, sharedCount, eraseShared] at ih ⊢ <;> omega

/-! ## Conformance vectors & mutant kills

Replayed on the compiled writers by `field_splice_matches_lean_conformance_vectors`.
Field indices are `PayloadField::Commit = 0` and `PayloadField::Patch = 25`.
The tuple is `tuple(3)` (`0x93`), owned `"d"` (`0xa1 'd'`), shared `5u8`
(`0x05`) and shared `"ab"` (`0xa2 'a' 'b'`); the map is `map(3)` (`0x83`)
with shared `"x"`, owned `"y" = 7u8`, shared `"z"`. -/

def vecTuple : List TupleElem :=
  [.frame [147], .frame [161, 100], .shared 0 [5], .shared 25 [162, 97, 98]]

def vecSlots : List WireSlot :=
  [.shared [161, 120] 0 [5], .owned [161, 121] [7], .shared [161, 122] 25 [162, 97, 98]]

def vecRecorded := record vecTuple 0 (fun _ => none)

theorem vector_payload : vecRecorded.1 = [147, 161, 100, 5, 162, 97, 98] := by decide

theorem vector_spans : vecRecorded.2 0 = some (3, 4) ∧ vecRecorded.2 25 = some (4, 7) := by
  decide

theorem vector_map :
    spliceMap [131] vecRecorded.1 vecRecorded.2 vecSlots =
      some [131, 161, 120, 5, 161, 121, 7, 161, 122, 162, 97, 98] := by decide

theorem vector_map_is_reference :
    spliceMap [131] vecRecorded.1 vecRecorded.2 vecSlots = some (reference [131] vecSlots) := by
  decide

/-- Mutant: a recorder that records `[end, end)` for each shared value. -/
def recordEndOnly : List TupleElem → Nat → Spans → Bytes × Spans
  | [], _, s => ([], s)
  | .frame b :: es, pos, s =>
    let r := recordEndOnly es (pos + b.length) s
    (b ++ r.1, r.2)
  | .shared f b :: es, pos, s =>
    let r := recordEndOnly es (pos + b.length) (update s f (pos + b.length, pos + b.length))
    (b ++ r.1, r.2)

theorem mutant_end_only_killed :
    let r := recordEndOnly vecTuple 0 (fun _ => none)
    spliceMap [131] r.1 r.2 vecSlots ≠ some (reference [131] vecSlots) := by decide

/-- Mutant: the patch slot reads its neighbouring (commit) field's span. -/
def neighbourSpans : Spans := fun g => if g = 25 then vecRecorded.2 0 else vecRecorded.2 g

theorem mutant_neighbour_span_killed :
    spliceMap [131] vecRecorded.1 neighbourSpans vecSlots ≠ some (reference [131] vecSlots) := by
  decide

end PayloadFieldSplice
