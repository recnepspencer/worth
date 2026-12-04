// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks.rs:119-148 sha256:4dbaa88ccd8ce968b334765d69eec3b90b25477feee5b95a463e9b42f604e1f0
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks/checkpoint.rs:14-54 sha256:cc225fdf0525f43cb79d00d8bacd75df5d8e72c9a423efa5d1ba8e3a2b7b0380
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/staging/flush.rs:207-220 sha256:10a84c9f368c61eb096b0a1709e8eb7a7471efae6c156b8a3f1b6432f3dacdec
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks/read.rs:29-82 sha256:42a4c593b69ed13df898d8fbf78bebcde8b7ccbf49fdaf216d432242a73807b3
module ordered_journal_chunks {
  type State = {
    durableChunks: int,
    head: int,
    reopened: bool
  }

  pure val priorHead = 1
  pure val newHead = priorHead + 1
  pure val chunkBytes = 2 * 1024 * 1024
  pure val payloadBytes = 42 * 1024 * 1024
  pure val requiredChunks = payloadBytes / chunkBytes
  pure val prior = { durableChunks: 0, head: priorHead, reopened: false }

  var state: State
  var earlyManifest: bool

  action init = all { state' = prior, earlyManifest' = false }
  action initEarlyManifest = all { state' = prior, earlyManifest' = true }
  action advance(successor: State): bool = all { state' = successor, earlyManifest' = earlyManifest }

  action appendChunk = all {
    not(state.reopened),
    state.head == priorHead,
    state.durableChunks < requiredChunks,
    advance(state.with("durableChunks", state.durableChunks + 1))
  }

  action selectManifest = all {
    not(state.reopened),
    state.head == priorHead,
    if (earlyManifest) state.durableChunks > 0 else state.durableChunks == requiredChunks,
    advance(state.with("head", newHead))
  }

  // The physical records survive. Recovery keeps the selected journal head.
  action crashAndReopen = advance(state.with("reopened", true))

  // A Store checkpoint can reclaim redo during staging. The durable records
  // remain available and the selected journal position is unchanged.
  action checkpointWal = all { not(state.reopened), advance(state) }

  action step = any { appendChunk, selectManifest, checkpointWal, crashAndReopen }

  val atomic = state.head == priorHead or (
    state.head == newHead and state.durableChunks * chunkBytes == payloadBytes
  )

  type Observation = { state: State, earlyManifest: bool }
  action start = init
  action replay(wanted: Observation): bool =
    if (wanted.state.reopened and not(state.reopened)) crashAndReopen
    else if (wanted.state.head != state.head) selectManifest
    else appendChunk

  def matches(wanted: Observation): bool =
    state == wanted.state and earlyManifest == wanted.earlyManifest
}
