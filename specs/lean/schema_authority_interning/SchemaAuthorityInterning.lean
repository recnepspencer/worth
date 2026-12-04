/-
A schema authority snapshot names each kind's schema only when it differs
from the primary schema.

Mirrors
  crates/worth-relational-contracts/src/schema/data/authority_snapshot/
    encoding.rs   `primary`, `schema_ref`, the kind tuples      -> `schemaRef`, `encode`
    decoding.rs   `resolve_schema`, the kind visitors           -> `resolve`, `decode`

Canonical commit frames (format v14) carry one snapshot per commit. A kind is
`[kind_id, kind_name, schema, ...]` where `schema` is `nil` exactly when the
kind belongs to the primary schema and version (both present), and the
explicit `[schema_id, version]` pair otherwise. A schema is modelled as its
id bytes and version; the remaining kind slots are modelled by `id` and
`name` and are copied unchanged.

  * `roundtrip`: decoding restores exactly the encoded kinds, for every
    primary (present or absent) and every kind list;
  * `canonical`: a wire that decodes is the encoding of what it decodes to,
    so exactly one byte form exists per snapshot. This is what the decoder's
    refusal of an explicitly written primary schema buys;
  * `member_slots_cost_one`, `explicit_slots_cost_the_schema`: when every
    kind belongs to the primary schema, each schema slot costs one byte
    whatever the schema id's length, where writing it out costs
    `3 + id length` per kind;
  * `decodeM_steps`: decoding takes one step per kind.

The digest of a snapshot is computed from its parts, not from these bytes,
and is unchanged; it is not modelled. The compiled codec is exercised by the
Rust tests in `authority_snapshot/encoding_tests.rs`, including
`schema_interning_matches_lean_conformance_vectors`, which replays the
vectors below.
-/

-- proof-mirror: crates/worth-relational-contracts/src/schema/data/authority_snapshot/encoding.rs:28-42 sha256:d8eae695e198ceeb9236becb1ccade765225970b00ffa9cb935b4c4e5121fc3c
-- proof-mirror: crates/worth-relational-contracts/src/schema/data/authority_snapshot/encoding.rs:61-92 sha256:6e99c1cfbd0fb0fa96ec58699ad796293f97633626c17bad32f76c6de780a89c
-- proof-mirror: crates/worth-relational-contracts/src/schema/data/authority_snapshot/decoding.rs:26-40 sha256:31f657796517cdf4a15435bea671e822b9b3356ea410e38a9158a5bf2711948a
-- proof-mirror: crates/worth-relational-contracts/src/schema/data/authority_snapshot/decoding.rs:169-242 sha256:876250ef9037f11ec4b07873a90a997060a4adafaf2a7b83feade2f643853f9e
namespace SchemaAuthorityInterning

/-- A schema: its id bytes and its version. -/
abbrev Schema := List Nat × Nat
/-- `encoding::Primary`: present only when both primary fields are. -/
abbrev Primary := Option Schema

structure Kind where
  id : Nat
  name : List Nat
  schema : Schema
  deriving DecidableEq, Repr

structure WireKind where
  id : Nat
  name : List Nat
  schema : Option Schema
  deriving DecidableEq, Repr

/-- `schema_ref`: `none` exactly when the kind belongs to the primary. -/
def schemaRef (p : Primary) (s : Schema) : Option Schema :=
  if p = some s then none else some s

/-- `resolve_schema`: `nil` takes the primary; an explicit primary is refused. -/
def resolve (p : Primary) : Option Schema → Option Schema
  | none => p
  | some s => if p = some s then none else some s

def encodeKind (p : Primary) (k : Kind) : WireKind := ⟨k.id, k.name, schemaRef p k.schema⟩

def decodeKind (p : Primary) (w : WireKind) : Option Kind :=
  (resolve p w.schema).map fun s => ⟨w.id, w.name, s⟩

def encode (p : Primary) (ks : List Kind) : List WireKind := ks.map (encodeKind p)

def decode (p : Primary) : List WireKind → Option (List Kind)
  | [] => some []
  | w :: ws =>
    match decodeKind p w, decode p ws with
    | some k, some ks => some (k :: ks)
    | _, _ => none

theorem resolve_schemaRef (p : Primary) (s : Schema) : resolve p (schemaRef p s) = some s := by
  unfold schemaRef
  by_cases h : p = some s
  · simp [h, resolve]
  · simp [h, resolve]

theorem schemaRef_resolve (p : Primary) (o : Option Schema) (s : Schema)
    (h : resolve p o = some s) : schemaRef p s = o := by
  cases o with
  | none =>
    simp only [resolve] at h
    simp [schemaRef, h]
  | some t =>
    simp only [resolve] at h
    by_cases hp : p = some t
    · simp [hp] at h
    · simp only [hp, ↓reduceIte, Option.some.injEq] at h
      subst h
      simp [schemaRef, hp]

theorem roundtrip (p : Primary) (ks : List Kind) : decode p (encode p ks) = some ks := by
  induction ks with
  | nil => rfl
  | cons k ks ih =>
    simp only [encode, List.map_cons] at ih ⊢
    simp [decode, ih, decodeKind, encodeKind, resolve_schemaRef]

theorem canonical (p : Primary) (ws : List WireKind) (ks : List Kind)
    (h : decode p ws = some ks) : encode p ks = ws := by
  induction ws generalizing ks with
  | nil =>
    simp [decode] at h
    subst h
    rfl
  | cons w ws ih =>
    simp only [decode] at h
    split at h
    · rename_i k ks' hk hks
      simp only [Option.some.injEq] at h
      subst h
      simp only [decodeKind, Option.map_eq_some_iff] at hk
      obtain ⟨s, hs, rfl⟩ := hk
      simp [encode, encodeKind, schemaRef_resolve p w.schema s hs]
      exact ih ks' hks
    · cases h

/-! ## Size: a member's schema slot costs one byte -/

/-- Minimum MessagePack bytes of one schema slot: `nil` (`1`), or a 2-array
of a schema id string and version (exact `3 + id.length` for fixstr `≤ 31 B`
and fixint version `≤ 127`; a conservative lower bound for longer `str8` ids). -/
def slotBytes : Option Schema → Nat
  | none => 1
  | some (id, _) => 3 + id.length

def schemaBytes : List WireKind → Nat
  | [] => 0
  | w :: ws => slotBytes w.schema + schemaBytes ws

theorem member_slots_cost_one (s : Schema) (ks : List Kind)
    (hm : ∀ k ∈ ks, k.schema = s) : schemaBytes (encode (some s) ks) = ks.length := by
  induction ks with
  | nil => rfl
  | cons k ks ih =>
    have hk : k.schema = s := hm k (List.mem_cons_self ..)
    have ht := ih (fun k' hk' => hm k' (List.mem_cons_of_mem _ hk'))
    simp only [encode, List.map_cons] at ht ⊢
    simp only [schemaBytes, encodeKind, schemaRef, hk, ↓reduceIte, slotBytes, ht,
      List.length_cons]
    omega

/-- The explicit form every kind wrote before interning. -/
def explicitly (ks : List Kind) : List WireKind := ks.map fun k => ⟨k.id, k.name, some k.schema⟩

theorem explicit_slots_cost_the_schema (s : Schema) (ks : List Kind)
    (hm : ∀ k ∈ ks, k.schema = s) :
    schemaBytes (explicitly ks) = ks.length * (3 + s.1.length) := by
  induction ks with
  | nil => simp [explicitly, schemaBytes]
  | cons k ks ih =>
    have hk : k.schema = s := hm k (List.mem_cons_self ..)
    have ht := ih (fun k' hk' => hm k' (List.mem_cons_of_mem _ hk'))
    simp only [explicitly, List.map_cons] at ht ⊢
    simp only [schemaBytes, hk, slotBytes, ht, List.length_cons, Nat.succ_mul]
    omega

/-! ## Step bound -/

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-- `decode` charging one step per kind visited. -/
def decodeM (p : Primary) : List WireKind → TimeM (Option (List Kind))
  | [] => ⟨some [], 0⟩
  | w :: ws =>
    let rest := decodeM p ws
    ⟨match decodeKind p w, rest.val with
      | some k, some ks => some (k :: ks)
      | _, _ => none, rest.steps + 1⟩

theorem decodeM_val (p : Primary) (ws : List WireKind) : (decodeM p ws).val = decode p ws := by
  induction ws with
  | nil => rfl
  | cons w ws ih => simp [decodeM, decode, ih]

theorem decodeM_steps (p : Primary) (ws : List WireKind) : (decodeM p ws).steps = ws.length := by
  induction ws with
  | nil => rfl
  | cons w ws ih => simp [decodeM, ih]

/-! ## Concrete conformance vectors & mutant kills

Replayed on the compiled Rust codec by
`schema_interning_matches_lean_conformance_vectors`; the primary is `([5], 0)`. -/

def vecPrimary : Primary := some ([5], 0)

/-- Vector 1: a member writes nothing; another id or version writes its pair. -/
theorem vector_members_write_nothing :
    schemaRef vecPrimary ([5], 0) = none ∧
      schemaRef vecPrimary ([6], 0) = some ([6], 0) ∧
      schemaRef vecPrimary ([5], 1) = some ([5], 1) := by
  decide

/-- Vector 2: resolution restores both forms and refuses the primary written out. -/
theorem vector_resolution_refuses_explicit_primary :
    resolve vecPrimary none = some ([5], 0) ∧
      resolve vecPrimary (some ([6], 0)) = some ([6], 0) ∧
      resolve vecPrimary (some ([5], 0)) = none := by
  decide

/-- Vector 3: without a primary every kind writes its pair and `nil` is refused. -/
theorem vector_no_primary_writes_pairs :
    schemaRef none ([6], 0) = some ([6], 0) ∧ resolve none none = none := by
  decide

/-- Mutant: a decoder that accepts the primary written out. -/
def resolveMutantLenient (p : Primary) : Option Schema → Option Schema
  | none => p
  | some s => some s

def decodeMutantLenient (p : Primary) (ws : List WireKind) : Option (List Kind) :=
  ws.mapM fun w => (resolveMutantLenient p w.schema).map fun s => ⟨w.id, w.name, s⟩

/-- Concrete mutant kill: the lenient decoder admits a second byte form, so
`canonical` fails for it. -/
theorem mutant_lenient_decode_breaks_canonical :
    let ws : List WireKind := [⟨1, [7], some ([5], 0)⟩]
    decodeMutantLenient vecPrimary ws = some [⟨1, [7], ([5], 0)⟩] ∧
      encode vecPrimary [⟨1, [7], ([5], 0)⟩] ≠ ws := by
  decide

/-- Mutant: an encoder that always writes the pair. -/
def encodeMutantExplicit (_ : Primary) (ks : List Kind) : List WireKind := explicitly ks

/-- Concrete mutant kill: always writing the pair breaks `roundtrip` for a member. -/
theorem mutant_explicit_encode_breaks_roundtrip :
    decode vecPrimary (encodeMutantExplicit vecPrimary [⟨1, [7], ([5], 0)⟩]) = none := by
  decide

end SchemaAuthorityInterning
