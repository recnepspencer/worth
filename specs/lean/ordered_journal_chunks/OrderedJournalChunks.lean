-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks.rs:118-142 sha256:d92269afd0f5b2df6249a673228ecac81d483c2477a54e65390d50487f7c9a48
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/staging/flush.rs:207-220 sha256:10a84c9f368c61eb096b0a1709e8eb7a7471efae6c156b8a3f1b6432f3dacdec
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks/read.rs:29-82 sha256:42a4c593b69ed13df898d8fbf78bebcde8b7ccbf49fdaf216d432242a73807b3
import Lean

namespace OrderedJournalChunks

abbrev Chunk := List UInt8
abbrev Payload := List Chunk

/-- `staged` contains the successful, durable record receipts in payload order.
The selected journal does not include provisional record identities. -/
structure Publication where
  selected : Payload
  staged : Payload

def append (publication : Publication) (chunk : Chunk) : Publication :=
  { publication with staged := publication.staged ++ [chunk] }

def publish (publication : Publication) (planned : Payload) : Publication :=
  if publication.staged == planned then
    { publication with selected := publication.staged, staged := [] }
  else publication

def crash (publication : Publication) : Publication :=
  { publication with staged := [] }

theorem stagedFrom (prior initial written : Payload) :
    written.foldl append { selected := prior, staged := initial } =
      { selected := prior, staged := initial ++ written } := by
  induction written generalizing initial with
  | nil => simp
  | cons first rest ih => simp [append, ih, List.append_assoc]

theorem stagedPrefix (prior written : Payload) :
    written.foldl append { selected := prior, staged := [] } =
      { selected := prior, staged := written } := by
  simpa using stagedFrom prior [] written

theorem crashAfterIncompleteStage (prior written planned : Payload) (incomplete : written ≠ planned) :
    (crash (publish (written.foldl append { selected := prior, staged := [] }) planned)).selected
      = prior := by
  simp [stagedPrefix, publish, crash, incomplete]

theorem crashAfterManifest (prior planned : Payload) :
    (crash (publish (planned.foldl append { selected := prior, staged := [] }) planned)).selected
      = planned := by
  simp [stagedPrefix, publish, crash]

end OrderedJournalChunks
