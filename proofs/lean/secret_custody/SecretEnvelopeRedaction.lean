/-
The associated data a sealed secret is authenticated under, and why a field
sealed at one binding never opens at another.

Conformance: `associatedDataVector` is the exact byte list that
`worth_value::SecretBinding::associated_data` must produce for `fixture`.
The worth-value suite (`tests/suite/secrets.rs`) parses the list from this
file and compares it with the production bytes, and the theorem
`associated_data_wire_vector` proves the model produces the same list.
-/

namespace SecretEnvelopeRedaction

/-- A field's coordinates after fixed-width decoding and length-prefix
splitting: home, entity table, slot and generation, aspect and field names,
the key scope, and the key version. -/
structure Binding where
  home : BitVec 128
  table : BitVec 32
  slot : BitVec 64
  generation : BitVec 32
  aspect : List UInt8
  field : List UInt8
  scope : List UInt8
  version : BitVec 32
  deriving DecidableEq

def littleEndian (width value : Nat) : List UInt8 :=
  (List.range width).map fun index => UInt8.ofNat (value / 256 ^ index)

def framedName (name : List UInt8) : List UInt8 :=
  littleEndian 8 name.length ++ name

def associatedData (binding : Binding) : List UInt8 :=
  "worth.secret.envelope.v1".toUTF8.data.toList ++ [0] ++
  littleEndian 16 binding.home.toNat ++ littleEndian 4 binding.table.toNat ++
  littleEndian 8 binding.slot.toNat ++ littleEndian 4 binding.generation.toNat ++
  framedName binding.aspect ++ framedName binding.field ++ framedName binding.scope ++
  littleEndian 4 binding.version.toNat

/-- The AEAD verifies only under the associated data it sealed with; the
model abstracts the cipher to that comparison. -/
def authenticate (sealedAt requestedAt : Binding) : Bool :=
  decide (associatedData sealedAt = associatedData requestedAt)

theorem accepts_own_binding (original : Binding) :
    authenticate original original = true := by
  simp [authenticate]

theorem refuses_foreign_binding {sealedAt requestedAt : Binding}
    (different : associatedData sealedAt ≠ associatedData requestedAt) :
    authenticate sealedAt requestedAt = false := by
  simp [authenticate, different]

def fixture : Binding :=
  ⟨0x03030303030303030303030303030303, 6, 7, 8, [65], [70], [115], 2⟩

/-- The bytes of `associatedData fixture`. -/
def associatedDataVector : Array UInt8 :=
  #[119,111,114,116,104,46,115,101,99,114,101,116,46,101,110,118,101,108,111,112,101,46,118,49,0,
    3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,6,0,0,0,7,0,0,0,0,0,0,0,8,0,0,0,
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

end SecretEnvelopeRedaction
