
import Lean

-- proof-mirror: crates/worth-relational-contracts/src/schema/data/authority_snapshot/carried_projection.rs:21-32 sha256:4411d51aa41bb6dd56575924b21db1347fa0ad0389351e4fe38169923b2afe6c
-- proof-mirror: crates/worth-relational-contracts/src/schema/snapshot_compilation.rs:101-108 sha256:a3a3496d7e1dd02e305abefe5c41b19dcebc9ab177716fc97fa0d73e07a53159
-- proof-mirror: crates/worth-relational-branch/src/history/data/canonical_commit_envelope/payload_encoding/field_splice.rs:177-185 sha256:3a4e165360b08a4d9df9db27da3bb086e8aaba75606b67e5b5492d1f08d3f774
namespace SchemaWireSplice

abbrev Bytes := List UInt8

inductive Source
  | configuration
  | request
  deriving DecidableEq

structure Projection where
  encoded : Bytes
  retained : Option Bytes
  deriving DecidableEq

/-- The configuration compiler creates wire bytes with the immutable snapshot.
    Request compilation and wire readmission can use the uncached serializer. -/
def compile (bytes : Bytes) : Source → Projection
  | .configuration => ⟨bytes, some bytes⟩
  | .request => ⟨bytes, none⟩

def schemaValue (projection : Projection) : Bytes :=
  projection.retained.getD projection.encoded

def artifact (beforeSchema afterSchema : Bytes) (projection : Projection) : Bytes :=
  beforeSchema ++ schemaValue projection ++ afterSchema

theorem equivalent_field (bytes : Bytes) (source : Source) :
    schemaValue (compile bytes source) = bytes := by
  cases source <;> rfl

theorem equivalent_artifact (beforeSchema bytes afterSchema : Bytes) (source : Source) :
    artifact beforeSchema afterSchema (compile bytes source) =
      beforeSchema ++ bytes ++ afterSchema := by
  simp [artifact, equivalent_field]

theorem request_compilation_retains_no_wire (bytes : Bytes) :
    (compile bytes .request).retained = none := rfl

theorem configured_frame_skips_schema_serialization (bytes : Bytes) :
    (compile bytes .configuration).retained = some bytes := rfl

/-- Using wire bytes from a different schema changes the artifact. -/
example : artifact [130, 161] [192] ⟨[145, 9], some [145, 8]⟩ ≠
    artifact [130, 161] [192] (compile [145, 9] .configuration) := by decide

end SchemaWireSplice
