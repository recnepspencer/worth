-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_runtime/secret_reveal.rs:65-83 sha256:607e7fbf2b7907b6fd15ec0ad964da28dcd7dda55bdac356ffe6017a292eb7da
-- proof-mirror: crates/worth-foundational/src/secrets/binding.rs:16-28 sha256:4f333d8395c86d08f9533e21ee9dcea44c397376a38823a958b7ec33d49193e0
-- proof-mirror: crates/worth-foundational/src/secrets/field.rs:8-11 sha256:c65a74817044750d61fea661a706790a28749dd384f5863c8459fba2a5be892d
-- proof-mirror: crates/worth-foundational/src/secrets/field.rs:38-42 sha256:38d5acbb576f031aaf39334ad7c573b44da6e4d0cf3e4a229694e7b845098042
-- proof-mirror: crates/worth-foundational/src/secrets/custody.rs:110-145 sha256:c5cfdcaf7ddd41488350ab48b83da9f14ce6ca8dd0c2bd00227b688dab5a61a0
-- proof-mirror: crates/worth-foundational/src/secrets/custody.rs:153-185 sha256:ad256832e153e3f8ac890191903b5574b5c69547d4cf682f5ad3c6737915523a
-- proof-mirror: crates/worth-foundational/src/secrets/prepared_seal.rs:52-79 sha256:4ebee2db76d031619f660649858f9833b8a24e59171541fe1e7094daf50e1407
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/secret_custody.rs:45-53 sha256:b64d0b361ba1e6b06304db08794543ddf380a937cee7eea7fbd5720bafd23a54

namespace SecretEnvelopeRedaction

/-- Coordinates after fixed-width decoding and length-prefix splitting.
The native entity coordinate includes its partition and generation. -/
structure Binding where
  home : BitVec 128
  partition : BitVec 32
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
  littleEndian 16 binding.home.toNat ++ littleEndian 4 binding.partition.toNat ++
  littleEndian 8 binding.slot.toNat ++ littleEndian 4 binding.generation.toNat ++
  framedName binding.aspect ++ framedName binding.field ++ framedName binding.scope ++
  littleEndian 4 binding.version.toNat

/-- The protocol model treats authenticator verification under a different
associated-data message as refusal. It abstracts the AEAD primitive. -/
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

theorem associated_data_wire_vector :
    associatedData fixture =
      [119,111,114,116,104,46,115,101,99,114,101,116,46,101,110,118,101,108,111,112,101,46,118,49,0,
       3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,6,0,0,0,7,0,0,0,0,0,0,0,8,0,0,0,
       1,0,0,0,0,0,0,0,65,1,0,0,0,0,0,0,0,70,1,0,0,0,0,0,0,0,115,2,0,0,0] := by decide

theorem refuses_reused_slot_at_new_generation :
    authenticate fixture { fixture with generation := 9 } = false := by decide

theorem refuses_ambiguous_names :
    authenticate { fixture with aspect := [65, 70], field := [115] }
      { fixture with aspect := [65], field := [70, 115] } = false := by decide

structure Summary where
  digest : List UInt8
  version : BitVec 32
  scope : List UInt8

structure CustodiedField where
  summary : Summary
  sealedBytes : List UInt8

def readField (field : CustodiedField) : Summary := field.summary

theorem ordinary_read_observes_only_the_summary (summary : Summary)
    (first second : List UInt8) :
    readField ⟨summary, first⟩ = readField ⟨summary, second⟩ := rfl

def admitReveal (entityRead secretRead : Bool) : Bool :=
  entityRead && secretRead

theorem no_open_without_both_grants (entityRead secretRead : Bool)
    (admitted : admitReveal entityRead secretRead = true) :
    entityRead = true ∧ secretRead = true := by
  simpa [admitReveal] using admitted

inductive Opening where
  | admitted
  | missingKeyProvider
  deriving DecidableEq

def admitHome (declaresSecrets providerPresent : Bool) : Opening :=
  if declaresSecrets && !providerPresent then .missingKeyProvider else .admitted

theorem no_plaintext_downgrade :
    admitHome true false = .missingKeyProvider := by decide

theorem admits_keyed_secret_home :
    admitHome true true = .admitted := by decide

end SecretEnvelopeRedaction
