-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks.rs:94-123 sha256:4dbaa88ccd8ce968b334765d69eec3b90b25477feee5b95a463e9b42f604e1f0
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_publication/retention.rs:14-157 sha256:4b4745a64df983ab5050ef7cfb2cd857af2c3baf938f7e117ad85ec601f0ed60
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks/checkpoint.rs:16-47 sha256:9996a02c7dc8524c89cfcd00640f18397637babb3769b6e4b179cb4d8cfe8575
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/staging/flush.rs:291-304 sha256:10a84c9f368c61eb096b0a1709e8eb7a7471efae6c156b8a3f1b6432f3dacdec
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

/-- In chunk units, partition the durable prefix into checkpoint-covered
records and those that recovery still needs to redo from the WAL. -/
structure WalWindow where
  journal : Publication
  coveredChunks : Nat
  walChunks : Nat

def withinWindow (capacity : Nat) (window : WalWindow) : Prop :=
  window.coveredChunks + window.walChunks = window.journal.staged.length ∧
    window.walChunks ≤ capacity

def appendWal (capacity : Nat) (window : WalWindow) (chunk : Chunk) : Option WalWindow :=
  if window.walChunks < capacity then
    some { window with journal := append window.journal chunk, walChunks := window.walChunks + 1 }
  else none

def checkpointWal (window : WalWindow) : WalWindow :=
  { window with coveredChunks := window.journal.staged.length, walChunks := 0 }

def recoverableChunks (window : WalWindow) : Payload :=
  window.journal.staged.take window.coveredChunks ++
    (window.journal.staged.drop window.coveredChunks).take window.walChunks

theorem appendConsumesWal (capacity : Nat) (window : WalWindow) (chunk : Chunk)
    (funded : window.walChunks < capacity) (valid : withinWindow capacity window) :
    ∃ next, appendWal capacity window chunk = some next ∧ withinWindow capacity next ∧
      next.walChunks = window.walChunks + 1 := by
  let next := { window with journal := append window.journal chunk, walChunks := window.walChunks + 1 }
  refine ⟨next, by simp [appendWal, funded, next], ?_, rfl⟩
  dsimp [next]
  have tally := valid.1
  simp only [withinWindow, append, List.length_append, List.length_cons, List.length_nil, Nat.zero_add]
  omega

theorem fullWalRefusesAppend (capacity : Nat) (window : WalWindow) (chunk : Chunk)
    (full : window.walChunks = capacity) : appendWal capacity window chunk = none := by
  simp [appendWal, full]

theorem checkpointRetiresDurableRedo (capacity : Nat) (window : WalWindow)
    (valid : withinWindow capacity window) (pending : 0 < window.walChunks) :
    withinWindow capacity (checkpointWal window) ∧
      window.coveredChunks < (checkpointWal window).coveredChunks ∧
      recoverableChunks (checkpointWal window) = window.journal.staged ∧
      (crash (checkpointWal window).journal).selected = window.journal.selected := by
  refine ⟨by simp [withinWindow, checkpointWal], ?_, ?_, rfl⟩
  · change window.coveredChunks < window.journal.staged.length
    rw [← valid.1]
    omega
  · simp [recoverableChunks, checkpointWal]

def checkpointUndurableMutant (window : WalWindow) : WalWindow :=
  { checkpointWal window with coveredChunks := window.journal.staged.length + 1 }

theorem prematureRedoRetirementViolatesWindow (capacity : Nat) (window : WalWindow) :
    ¬ withinWindow capacity (checkpointUndurableMutant window) := by
  simp [withinWindow, checkpointUndurableMutant, checkpointWal]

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
