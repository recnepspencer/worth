// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks.rs:117-142 sha256:e1d610219432d2b0101d75d5bde45fcab06719755539e2ba98ded30bbd7f4ebc
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/staging/flush.rs:207-220 sha256:10a84c9f368c61eb096b0a1709e8eb7a7471efae6c156b8a3f1b6432f3dacdec
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks/read.rs:29-82 sha256:42a4c593b69ed13df898d8fbf78bebcde8b7ccbf49fdaf216d432242a73807b3
module ordered_journal_chunks {
  type State = {
    durableChunks: int,
    selectedChunks: int,
    manifestSelected: bool
  }

  pure val priorCommit = 1
  pure val chunkBytes = 8 * 1024 * 1024
  pure val requiredChunks = 6
  pure val prior = { durableChunks: 0, selectedChunks: priorCommit, manifestSelected: false }

  var state: State
  var earlyManifest: bool

  action init = all { state' = prior, earlyManifest' = false }
  action initEarlyManifest = all { state' = prior, earlyManifest' = true }

  action advance(successor: State): bool = all { state' = successor, earlyManifest' = earlyManifest }

  action appendChunk = all {
    not(state.manifestSelected),
    state.durableChunks < requiredChunks,
    advance(state.with("durableChunks", state.durableChunks + 1))
  }

  action selectManifest = all {
    not(state.manifestSelected),
    if (earlyManifest) state.durableChunks > 0 else state.durableChunks == requiredChunks,
    advance(state.with("manifestSelected", true).with("selectedChunks", state.durableChunks))
  }

  action crashAndReopen = advance(
    if (state.manifestSelected) state else prior
  )

  action step = any { appendChunk, selectManifest, crashAndReopen }

  val atomic = if (state.manifestSelected)
    state.selectedChunks == requiredChunks
      and state.selectedChunks * chunkBytes > 40 * 1024 * 1024
    else state.selectedChunks == priorCommit

  type Observation = { state: State, earlyManifest: bool }
  action start = init
  action replay(wanted: Observation): bool =
    if (wanted.state.manifestSelected and not(state.manifestSelected)) selectManifest
    else if (wanted.state.durableChunks == state.durableChunks + 1) appendChunk
    else crashAndReopen
  def matches(wanted: Observation): bool =
    state == wanted.state and earlyManifest == wanted.earlyManifest
}
