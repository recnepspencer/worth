// proof-mirror: workspaces/worth-store/crates/worth-store-recovery-runtime/src/orchestration/recovery.rs:10-19 sha256:b384c5fa602a924bf7f92ee86148ee56a0ef7195d83b0ba1a95196c9885bc247
// proof-mirror: workspaces/worth-store/crates/worth-store-recovery-runtime/src/orchestration/publication.rs:18-65 sha256:0e996363ad202d17178a671aa256aac1856c9debd5d403eb3ad767465206cb96
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/work/recovery/effect_obligation.rs:70-173 sha256:25b247ec332cc2fb059c3ad6616f56fced81970ea8b46b0b69c57819da741426
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/instance/executor/publication.rs:161-171 sha256:89bf2e7868555076848234ebab262fa2672a8c11d1757f88247b34764248b85d
// Unpublished WAL roots are consumed in order, with one catalog replacement
// when the suffix has been applied. The checkpoint stream owns one durable
// obligation from successful creation until closure or an uncertain effect.
module wal_recovery_settlement {
  type Phase = Writing | Replaying | Serving
  type Fault = Success | Indeterminate
  type Variant = Current | TrustFileExistence | KeepFaultedStream

  var phase: Phase
  pure val implementation = Current
  var durable: int
  var replayed: int
  var catalogWrites: int
  var streamOpen: bool
  var creationRecord: bool
  var checkpointFaulted: bool
  var extentAllocated: bool
  var filePresent: bool
  var deferredWrite: bool

  action init = all {
    phase' = Writing,
    durable' = 0,
    replayed' = 0,
    catalogWrites' = 0,
    streamOpen' = false,
    creationRecord' = false,
    checkpointFaulted' = false,
    extentAllocated' = false,
    filePresent' = false,
    deferredWrite' = false,
  }


  action wal = all {
    phase == Writing,
    durable < 4,
    durable' = durable + 1,
    phase' = phase,
    replayed' = replayed,
    catalogWrites' = catalogWrites,
    streamOpen' = streamOpen,
    creationRecord' = creationRecord,
    checkpointFaulted' = checkpointFaulted,
    extentAllocated' = extentAllocated,
    filePresent' = filePresent,
    deferredWrite' = deferredWrite,
  }

  action crash = all {
    phase == Writing,
    phase' = Replaying,
    streamOpen' = false,
    durable' = durable,
    replayed' = replayed,
    catalogWrites' = catalogWrites,
    creationRecord' = creationRecord,
    checkpointFaulted' = checkpointFaulted,
    extentAllocated' = extentAllocated,
    filePresent' = filePresent,
    deferredWrite' = deferredWrite,
  }

  action nextMember = all {
    phase == Replaying,
    replayed < durable,
    replayed' = replayed + 1,
    phase' = phase,
    durable' = durable,
    catalogWrites' = catalogWrites,
    streamOpen' = streamOpen,
    creationRecord' = creationRecord,
    checkpointFaulted' = checkpointFaulted,
    extentAllocated' = extentAllocated,
    filePresent' = filePresent,
    deferredWrite' = deferredWrite,
  }

  action publish = all {
    phase == Replaying,
    replayed == durable,
    phase' = Serving,
    catalogWrites' = if (durable > 0) 1 else 0,
    durable' = durable,
    replayed' = replayed,
    streamOpen' = streamOpen,
    creationRecord' = creationRecord,
    checkpointFaulted' = checkpointFaulted,
    extentAllocated' = extentAllocated,
    filePresent' = filePresent,
    deferredWrite' = deferredWrite,
  }

  action openStream = all {
    phase == Writing,
    not(streamOpen),
    not(checkpointFaulted),
    streamOpen' = true,
    creationRecord' = true,
    phase' = phase,
    durable' = durable,
    replayed' = replayed,
    catalogWrites' = catalogWrites,
    checkpointFaulted' = checkpointFaulted,
    extentAllocated' = extentAllocated,
    filePresent' = filePresent,
    deferredWrite' = deferredWrite,
  }

  action streamStep = {
    nondet result = Set(Success, Indeterminate).oneOf()
    streamEffect(result)
  }

  action streamEffect(result: Fault): bool = all {
    phase == Writing,
    streamOpen,
    streamOpen' = (result == Success or implementation == KeepFaultedStream),
    checkpointFaulted' = (result == Indeterminate),
    phase' = phase,
    durable' = durable,
    replayed' = replayed,
    catalogWrites' = catalogWrites,
    creationRecord' = creationRecord,
    extentAllocated' = extentAllocated,
    filePresent' = filePresent,
    deferredWrite' = deferredWrite,
  }

  action closeStream = all {
    phase == Writing,
    streamOpen,
    not(checkpointFaulted),
    streamOpen' = false,
    creationRecord' = false,
    phase' = phase,
    durable' = durable,
    replayed' = replayed,
    catalogWrites' = catalogWrites,
    checkpointFaulted' = checkpointFaulted,
    extentAllocated' = extentAllocated,
    filePresent' = filePresent,
    deferredWrite' = deferredWrite,
  }

  action selectExtent = all {
    phase == Writing,
    not(deferredWrite),
    nondet allocated = Set(true, false).oneOf()
    nondet existing = Set(true, false).oneOf()
    all {
      extentAllocated' = allocated,
      filePresent' = existing,
      phase' = phase,
      durable' = durable,
      replayed' = replayed,
      catalogWrites' = catalogWrites,
      streamOpen' = streamOpen,
      creationRecord' = creationRecord,
      checkpointFaulted' = checkpointFaulted,
      deferredWrite' = deferredWrite,
    }
  }

  action writeExtent = all {
    phase == Writing,
    filePresent,
    deferredWrite' = (extentAllocated or implementation == TrustFileExistence),
    phase' = phase,
    durable' = durable,
    replayed' = replayed,
    catalogWrites' = catalogWrites,
    streamOpen' = streamOpen,
    creationRecord' = creationRecord,
    checkpointFaulted' = checkpointFaulted,
    extentAllocated' = extentAllocated,
    filePresent' = filePresent,
  }

  action step = any { wal, crash, nextMember, publish, openStream, streamStep,
    closeStream, selectExtent, writeExtent }

  val OneCatalogReplacement = if (phase == Serving)
    replayed == durable and catalogWrites == (if (durable > 0) 1 else 0)
    else catalogWrites == 0 and replayed <= durable
  val NoOpenFaultedStream = checkpointFaulted implies not(streamOpen) and creationRecord
  val DeferredWriteRequiresAllocation = deferredWrite implies extentAllocated
}
