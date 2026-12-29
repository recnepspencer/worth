/-
The associated data a sealed secret is authenticated under, and why a field
sealed at one binding never opens at another.

Conformance: `associatedDataVector` is the exact byte list that
`worth_value::SecretBinding::associated_data` must produce for `fixture`.
The worth-value suite (`crates/worth-value/tests/suite/secrets.rs`) parses the list
from this file and compares it with the production bytes, and the theorem
`associated_data_wire_vector` proves the model produces the same list.
-/

/- Assumptions & Code-Path Map
System guarantee: a field sealed at one binding, cipher suite and key
version never authenticates at any other (`refuses_foreign_binding`), because
the associated data is injective over bindings that fit their length
prefixes (`associatedData_injective`).

Assumptions:
  A1 The associated data is the domain separator, a zero byte, the
     envelope's one-byte `CipherSuite` tag, fixed-width little-endian home,
     table, slot and generation, length-framed aspect, field and scope
     names, and the key version:
     `SecretBinding::associated_data`
     (crates/worth-value/src/secrets/custody.rs). Every framing defect is a
     mutant in `mutants.py`.
  A2 The AEAD authenticates only under the associated data it sealed with
     (environment: the cipher's integrity).
  A3 Names fit their 64-bit length prefixes (any in-memory name does).
  Reachability: `associated_data_wire_vector` is the exact production byte
  list (crates/worth-value/tests/suite/secrets.rs) and the refusal
  witnesses are concrete foreign bindings.

Modeled Rust paths: crates/worth-value/src/secrets/custody.rs.

Unmodeled Rust paths: key derivation, rotation and storage of keys, the
  cipher itself, redaction of secrets in logs and errors, and disclosure of
  secrets to audiences (authz/FieldDisclosureNonInterference.lean).

Rust witnesses:
  crates/worth-value/tests/suite/secrets.rs::associated_data_matches_the_lean_conformance_vector
-/

namespace SecretEnvelopeRedaction

/-- A field's coordinates after fixed-width decoding and length-prefix
splitting: home, entity table, slot and generation, aspect and field names,
the key scope, the key version, and the envelope's cipher suite tag. -/
structure Binding where
  home : BitVec 128
  table : BitVec 32
  slot : BitVec 64
  generation : BitVec 32
  aspect : List UInt8
  field : List UInt8
  scope : List UInt8
  version : BitVec 32
  suite : BitVec 8
  deriving DecidableEq

/-- `value` as `width` little-endian bytes, as Rust's `to_le_bytes` lays it out. -/
def littleEndian : Nat → Nat → List UInt8
  | 0, _ => []
  | width + 1, value => UInt8.ofNat value :: littleEndian width (value / 256)

def framedName (name : List UInt8) : List UInt8 :=
  littleEndian 8 name.length ++ name

def associatedData (binding : Binding) : List UInt8 :=
  "worth.secret.envelope.v2".toUTF8.data.toList ++ [0] ++
  littleEndian 1 binding.suite.toNat ++
  littleEndian 16 binding.home.toNat ++ littleEndian 4 binding.table.toNat ++
  littleEndian 8 binding.slot.toNat ++ littleEndian 4 binding.generation.toNat ++
  framedName binding.aspect ++ framedName binding.field ++ framedName binding.scope ++
  littleEndian 4 binding.version.toNat

/-- The AEAD verifies only under the associated data it sealed with; the
model abstracts the cipher to that comparison. -/
def authenticate (sealedAt requestedAt : Binding) : Bool :=
  decide (associatedData sealedAt = associatedData requestedAt)

/-- Every name fits its `u64` length prefix, as every name in memory does. -/
def Binding.Fits (binding : Binding) : Prop :=
  binding.aspect.length < 256 ^ 8 ∧ binding.field.length < 256 ^ 8 ∧
    binding.scope.length < 256 ^ 8

theorem littleEndian_length (width value : Nat) :
    (littleEndian width value).length = width := by
  induction width generalizing value with
  | zero => rfl
  | succ width ih => simp [littleEndian, ih]

/-- Fixed-width little-endian bytes name one value below `256 ^ width`. -/
theorem littleEndian_injective {width a b : Nat} (ha : a < 256 ^ width)
    (hb : b < 256 ^ width) (same : littleEndian width a = littleEndian width b) : a = b := by
  induction width generalizing a b with
  | zero => simp only [Nat.pow_zero] at ha hb; omega
  | succ width ih =>
    simp only [littleEndian, List.cons.injEq] at same
    obtain ⟨low, high⟩ := same
    have low : a % 256 = b % 256 := by
      have := congrArg UInt8.toNat low
      simpa [UInt8.toNat_ofNat] using this
    have high : a / 256 = b / 256 := by
      rw [Nat.pow_succ'] at ha hb
      exact ih (Nat.div_lt_of_lt_mul ha) (Nat.div_lt_of_lt_mul hb) high
    omega

theorem fixed_width_lt {n : Nat} (word : BitVec (8 * n)) : word.toNat < 256 ^ n := by
  have := word.isLt
  rwa [Nat.pow_mul] at this

/-- Two bindings that fit their prefixes share associated data only when
they are the same binding: no field can be moved into another by re-framing
or by changing any coordinate. -/
theorem associatedData_injective {a b : Binding} (ha : a.Fits) (hb : b.Fits)
    (same : associatedData a = associatedData b) : a = b := by
  simp only [associatedData, framedName, List.append_assoc] at same
  have width := littleEndian_length
  obtain ⟨-, same⟩ := List.append_inj same rfl
  obtain ⟨-, same⟩ := List.append_inj same rfl
  obtain ⟨suite, same⟩ := List.append_inj same (by simp [width])
  obtain ⟨home, same⟩ := List.append_inj same (by simp [width])
  obtain ⟨table, same⟩ := List.append_inj same (by simp [width])
  obtain ⟨slot, same⟩ := List.append_inj same (by simp [width])
  obtain ⟨generation, same⟩ := List.append_inj same (by simp [width])
  obtain ⟨aspectLength, same⟩ := List.append_inj same (by simp [width])
  obtain ⟨aspect, same⟩ := List.append_inj same (littleEndian_injective ha.1 hb.1 aspectLength)
  obtain ⟨fieldLength, same⟩ := List.append_inj same (by simp [width])
  obtain ⟨field, same⟩ := List.append_inj same (littleEndian_injective ha.2.1 hb.2.1 fieldLength)
  obtain ⟨scopeLength, same⟩ := List.append_inj same (by simp [width])
  obtain ⟨scope, version⟩ := List.append_inj same (littleEndian_injective ha.2.2 hb.2.2 scopeLength)
  have suite := littleEndian_injective (fixed_width_lt (n := 1) a.suite)
    (fixed_width_lt (n := 1) b.suite) suite
  have home := littleEndian_injective (fixed_width_lt (n := 16) a.home)
    (fixed_width_lt (n := 16) b.home) home
  have table := littleEndian_injective (fixed_width_lt (n := 4) a.table)
    (fixed_width_lt (n := 4) b.table) table
  have slot := littleEndian_injective (fixed_width_lt (n := 8) a.slot)
    (fixed_width_lt (n := 8) b.slot) slot
  have generation := littleEndian_injective (fixed_width_lt (n := 4) a.generation)
    (fixed_width_lt (n := 4) b.generation) generation
  have version := littleEndian_injective (fixed_width_lt (n := 4) a.version)
    (fixed_width_lt (n := 4) b.version) version
  cases a
  cases b
  simp_all [BitVec.toNat_inj]

theorem accepts_own_binding (original : Binding) :
    authenticate original original = true := by
  simp [authenticate]

/-- A field sealed at one binding never opens at any other. -/
theorem refuses_foreign_binding {sealedAt requestedAt : Binding} (sealedFits : sealedAt.Fits)
    (requestedFits : requestedAt.Fits) (different : sealedAt ≠ requestedAt) :
    authenticate sealedAt requestedAt = false := by
  simp only [authenticate, decide_eq_false_iff_not]
  exact fun same => different (associatedData_injective sealedFits requestedFits same)

def fixture : Binding :=
  ⟨0x03030303030303030303030303030303, 6, 7, 8, [65], [70], [115], 2, 1⟩

/-- The bytes of `associatedData fixture`. -/
def associatedDataVector : Array UInt8 :=
  #[119,111,114,116,104,46,115,101,99,114,101,116,46,101,110,118,101,108,111,112,101,46,118,50,0,
    1,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,6,0,0,0,7,0,0,0,0,0,0,0,8,0,0,0,
    1,0,0,0,0,0,0,0,65,1,0,0,0,0,0,0,0,70,1,0,0,0,0,0,0,0,115,2,0,0,0]

theorem associated_data_wire_vector :
    associatedData fixture = associatedDataVector.toList := by decide

theorem refuses_reused_slot_at_new_generation :
    authenticate fixture { fixture with generation := 9 } = false := by decide

theorem refuses_other_table :
    authenticate fixture { fixture with table := 5 } = false := by decide

theorem refuses_ambiguous_names :
    authenticate { fixture with aspect := [65, 70], field := [115] }
      { fixture with aspect := [65], field := [70, 115] } = false := by decide

theorem refuses_other_scope :
    authenticate fixture { fixture with scope := [116] } = false := by decide

theorem refuses_other_suite :
    authenticate fixture { fixture with suite := 2 } = false := by decide

end SecretEnvelopeRedaction
