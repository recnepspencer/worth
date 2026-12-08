import Lean

-- proof-mirror: crates/worth-relational-contracts/src/durability/artifact_payload_emission/staged.rs:38-85 sha256:a72a6ec2f7b338498f3f5c0303ac5275716175485b5aa000352e46dd7fd5b4cc
-- proof-mirror: crates/worth-relational-branch/src/history/data/canonical_commit_envelope/payload_encoding/field_splice.rs:111-126 sha256:e80303b8a27057e3821deb12748d93ea88464c6beb5770bb1c5aaf72c74ac819

/-! Original payload spans count emitted and pending bytes exactly once. -/
namespace StagedPayloadPosition

abbrev Bytes := List Nat

structure Stage where
  emitted : Bytes
  pending : Bytes
  deriving DecidableEq, Repr

def stream (state : Stage) : Bytes := state.emitted ++ state.pending

def position (state : Stage) : Nat := state.emitted.length + state.pending.length

def append (capacity : Nat) (state : Stage) (input : Bytes) : Stage :=
  if input.length ≤ capacity - state.pending.length then
    ⟨state.emitted, state.pending ++ input⟩
  else if capacity ≤ input.length then
    ⟨stream state ++ input, []⟩
  else
    ⟨stream state, input⟩

theorem stream_after_write (capacity : Nat) (state : Stage) (input : Bytes) :
    stream (append capacity state input) = stream state ++ input := by
  simp only [append]
  split
  · simp [stream, List.append_assoc]
  · split <;> simp [stream]

theorem position_after_write (capacity : Nat) (state : Stage) (input : Bytes) :
    position (append capacity state input) = position state + input.length := by
  have h := congrArg List.length (stream_after_write capacity state input)
  simpa [stream, position, Nat.add_assoc] using h

def sinkWrites (capacity : Nat) (state : Stage) (input : Bytes) : Nat :=
  if input.length ≤ capacity - state.pending.length then 0
  else (if state.pending.isEmpty then 0 else 1) + (if capacity ≤ input.length then 1 else 0)

theorem sink_writes_at_most_two (capacity : Nat) (state : Stage) (input : Bytes) :
    sinkWrites capacity state input ≤ 2 := by
  unfold sinkWrites
  repeat (first | split | omega)

def vector : Stage := append 4 (append 4 ⟨[], []⟩ [1, 2, 3]) [4, 5]

theorem vector_stream : stream vector = [1, 2, 3, 4, 5] := by decide

theorem vector_position : position vector = 5 := by decide

theorem ignoring_buffer_mutant : vector.emitted.length ≠ position vector := by decide

end StagedPayloadPosition
