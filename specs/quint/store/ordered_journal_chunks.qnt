// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks.rs:94-123 sha256:4dbaa88ccd8ce968b334765d69eec3b90b25477feee5b95a463e9b42f604e1f0
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_publication/retention.rs:14-146 sha256:60da4fea3e5ee2ec60ece8a086f00f797f52b4c7fd0042ac10ce775515a52d54
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks/checkpoint.rs:16-47 sha256:9996a02c7dc8524c89cfcd00640f18397637babb3769b6e4b179cb4d8cfe8575
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/checkpoint/capture/execution.rs:118-131 sha256:0f819b7606f9ed42dfaad2656499fafb57ce78d3c0e22cf81b0405d14ea70cbe
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/staging/flush.rs:291-304 sha256:10a84c9f368c61eb096b0a1709e8eb7a7471efae6c156b8a3f1b6432f3dacdec
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks/read.rs:29-82 sha256:42a4c593b69ed13df898d8fbf78bebcde8b7ccbf49fdaf216d432242a73807b3
module ordered_journal_chunks {
  type State = {
    durableChunks: int,
    coveredChunks: int,
    walChunks: int,
    head: int,
    reopened: bool
  }

  pure val priorHead = 1
  pure val newHead = priorHead + 1
  pure val chunkBytes = 2 * 1024 * 1024
  pure val payloadBytes = 42 * 1024 * 1024
  pure val requiredChunks = payloadBytes / chunkBytes
  // Payload-chunk projection of the fixture's 64 MiB retained WAL window.
  // Covered chunks may still occupy the active segment physically.
  pure val walWindow = (64 * 1024 * 1024) / chunkBytes
  pure val prior = {
    durableChunks: 0, coveredChunks: 0, walChunks: 0, head: priorHead, reopened: false
  }

  var state: State
  var earlyManifest: bool
  var earlyCheckpoint: bool

  action initialize(manifestMutant: bool, checkpointMutant: bool): bool = all {
    state' = prior, earlyManifest' = manifestMutant, earlyCheckpoint' = checkpointMutant
  }
  action init = initialize(false, false)
  action initEarlyManifest = initialize(true, false)
  action initEarlyCheckpoint = initialize(false, true)

  action advance(successor: State): bool = all {
    state' = successor, earlyManifest' = earlyManifest, earlyCheckpoint' = earlyCheckpoint
  }

  action appendChunk = all {
    not(state.reopened),
    state.head == priorHead,
    state.durableChunks < requiredChunks,
    state.walChunks < walWindow,
    advance(state.with("durableChunks", state.durableChunks + 1)
                 .with("walChunks", state.walChunks + 1))
  }

  action selectManifest = all {
    not(state.reopened),
    state.head == priorHead,
    if (earlyManifest) state.durableChunks > 0 else state.durableChunks == requiredChunks,
    advance(state.with("head", newHead))
  }

  action crashAndReopen = advance(state.with("reopened", true))

  action checkpointWal = all {
    not(state.reopened),
    state.head == priorHead,
    state.walChunks > 0,
    advance(state.with("coveredChunks", state.durableChunks + (if (earlyCheckpoint) 1 else 0))
                 .with("walChunks", 0))
  }

  action step = any { appendChunk, selectManifest, checkpointWal, crashAndReopen }

  val atomic =
    0 <= state.coveredChunks and state.coveredChunks <= state.durableChunks
    and state.durableChunks <= requiredChunks
    and 0 <= state.walChunks and state.walChunks <= walWindow
    and state.coveredChunks + state.walChunks == state.durableChunks
    and (state.head == priorHead or (state.head == newHead and state.durableChunks == requiredChunks))

  type Observation = { state: State, earlyManifest: bool, earlyCheckpoint: bool }
  action start = init
  action replay(wanted: Observation): bool =
    if (wanted.state.reopened and not(state.reopened)) crashAndReopen
    else if (wanted.state.head != state.head) selectManifest
    else if (wanted.state.coveredChunks != state.coveredChunks) checkpointWal
    else appendChunk

  def matches(wanted: Observation): bool =
    state == wanted.state and earlyManifest == wanted.earlyManifest
      and earlyCheckpoint == wanted.earlyCheckpoint and atomic
}
