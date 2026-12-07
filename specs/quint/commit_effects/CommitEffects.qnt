// proof-mirror: workspaces/worth-query/crates/worth-query-execution-kernel/src/commit_effects/records.rs:32-43 sha256:f0745bdccd94fe51d586f31c89a81b69845db6b0a224de7bd67d628b13affb2e
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/application_aftermath/commit_records.rs:63-89 sha256:1a4e425239c3ecf84ea15b9b752da1b3baf3bf3e24774a09122f2c8a5405beca
// proof-mirror: crates/worth-runtime-world/src/publication/product_cas/durable.rs:155-179 sha256:d2b49457ab1a255e0b474d4d846206b3b73373aecceee0275c413067c8e845b7
// Native makes the writer and its records durable before World can select
// the commit. The non-bundled path can stop between those two effects.
module CommitEffects {
  const STAGE_DECLARED_RECORD: bool
  const FLUSH_ONE_MEMBER: bool
  const RECOVER_MEMBER_RECORD: bool

  type Member = { commit: bool, outbox: bool }
  type Attempt = {
    phase: str,
    declared: bool,
    staged: Member,
    durable: Member,
    native: Member,
    worldRecorded: bool,
    worldSelected: bool,
  }

  var attempt: Attempt

  pure val empty = { commit: false, outbox: false }
  action init = attempt' = {
    phase: "idle", declared: false, staged: empty, durable: empty, native: empty,
    worldRecorded: false, worldSelected: false,
  }

  action prepare(declared: bool): bool = all {
    attempt.phase == "idle",
    attempt' = {
      ...attempt,
      phase: "prepared",
      declared: declared,
      staged: { commit: true, outbox: declared and STAGE_DECLARED_RECORD },
      durable: { ...attempt.durable, outbox: declared and not(FLUSH_ONE_MEMBER) },
    },
  }

  action flush = all {
    attempt.phase == "prepared",
    val member = {
      commit: attempt.staged.commit,
      outbox: attempt.staged.outbox or attempt.durable.outbox,
    }
    attempt' = { ...attempt, phase: "flushed", durable: member, native: member },
  }

  action recordWorld = all {
    attempt.phase == "flushed",
    attempt' = { ...attempt, phase: "recorded", worldRecorded: true },
  }

  action publish = all {
    attempt.phase == "recorded",
    attempt' = { ...attempt, phase: "published", worldSelected: true },
  }

  action crash = attempt' = {
    ...attempt,
    phase: "reopened",
    staged: empty,
    native: {
      commit: attempt.durable.commit,
      outbox: RECOVER_MEMBER_RECORD and attempt.durable.outbox,
    },
    worldSelected: attempt.worldRecorded,
  }

  action step = any {
    {
      nondet declared = Set(false, true).oneOf()
      prepare(declared)
    },
    flush,
    recordWorld,
    publish,
    crash,
  }

  val NoOrphanOutbox = attempt.native.outbox implies (attempt.native.commit and attempt.declared)
  val NoMissingOutbox = (attempt.native.commit and attempt.declared) implies attempt.native.outbox
  val AtomicCommitEffects = and {
    NoOrphanOutbox,
    NoMissingOutbox,
    attempt.worldSelected implies attempt.native.commit,
  }
}

module CheckedCommitEffects {
  import CommitEffects(STAGE_DECLARED_RECORD = true, FLUSH_ONE_MEMBER = true,
    RECOVER_MEMBER_RECORD = true).*
}
