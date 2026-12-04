// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks.rs:118-142 sha256:d92269afd0f5b2df6249a673228ecac81d483c2477a54e65390d50487f7c9a48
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

  action step = any { appendChunk, selectManifest, crashAndReopen }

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
