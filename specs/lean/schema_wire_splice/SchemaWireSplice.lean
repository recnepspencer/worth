import Lean

-- proof-mirror: crates/worth-relational-contracts/src/schema/data/authority_snapshot/carried_projection/artifact_wire.rs:13-52 sha256:4adbdec15e2b24e19e02d21a03e50a54764b53c95879f84fc5656fb693187a92
-- proof-mirror: crates/worth-relational-branch/src/history/data/canonical_commit_envelope/payload_encoding/field_splice.rs:177-185 sha256:3a4e165360b08a4d9df9db27da3bb086e8aaba75606b67e5b5492d1f08d3f774
-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/prepared_payload.rs:63-74 sha256:9d0a9158b805eb417b4c79b9e742783624717fbbd474353f9e3c70c184d19134

namespace SchemaWireSplice

abbrev Bytes := List UInt8

/-- The result of the named serializer on one immutable projection.
    A cache lives on that exact projection and cannot be transferred. -/
structure Projection where
  encoded : Bytes
  cached : Option Bytes

def Sound (projection : Projection) : Prop :=
  ∀ bytes, projection.cached = some bytes → bytes = projection.encoded

def cache (projection : Projection) : Projection × Nat :=
  match projection.cached with
  | none => ({ projection with cached := some projection.encoded }, 1)
  | some _ => (projection, 0)

/-- The artifact sink uses the schema snapshot's retained bytes when present. -/
def schemaValue (projection : Projection) : Bytes :=
  projection.cached.getD projection.encoded

def artifact (beforeSchema afterSchema : Bytes) (projection : Projection) : Bytes :=
  beforeSchema ++ schemaValue projection ++ afterSchema

theorem equivalent_field (projection : Projection) (sound : Sound projection) :
    schemaValue projection = projection.encoded := by
  unfold schemaValue
  cases stored : projection.cached with
  | none => simp
  | some bytes => simpa using sound bytes stored

theorem cache_sound (projection : Projection) (sound : Sound projection) :
    Sound (cache projection).1 := by
  unfold cache
  split
  · intro bytes stored
    simp at stored
    exact stored.symm
  · exact sound

theorem equivalent_artifact (beforeSchema afterSchema : Bytes)
    (projection : Projection) (sound : Sound projection) :
    artifact beforeSchema afterSchema (cache projection).1 =
      beforeSchema ++ projection.encoded ++ afterSchema := by
  unfold artifact
  rw [equivalent_field _ (cache_sound projection sound)]
  cases stored : projection.cached <;> simp [cache, stored]

/-- Count schema serializations over repeated authored frames. The byte copy
    remains proportional to the required wire field length. -/
def serializationSteps : Nat → Projection → Nat
  | 0, _ => 0
  | n + 1, projection =>
      (cache projection).2 + serializationSteps n (cache projection).1

theorem warmed_frames_do_not_serialize (n : Nat) (bytes retained : Bytes) :
    serializationSteps n ⟨bytes, some retained⟩ = 0 := by
  induction n with
  | zero => rfl
  | succ n ih => simpa [serializationSteps, cache] using ih

theorem one_serialization_per_projection (n : Nat) (bytes : Bytes) :
    serializationSteps (n + 1) ⟨bytes, none⟩ = 1 := by
  simp [serializationSteps, cache, warmed_frames_do_not_serialize]

example : artifact [130, 161] [192] (cache ⟨[145, 8], none⟩).1 =
    [130, 161, 145, 8, 192] := by decide

/-- Sharing bytes on the receiver across a schema transition changes the frame. -/
example : artifact [130, 161] [192] ⟨[145, 9], some [145, 8]⟩ ≠
    artifact [130, 161] [192] (cache ⟨[145, 9], none⟩).1 := by decide

end SchemaWireSplice
