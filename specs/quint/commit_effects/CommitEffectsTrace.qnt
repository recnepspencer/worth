// The court observes the World head and counts native rows independently.
module CommitEffectsTrace {
  import CommitEffects(STAGE_DECLARED_RECORD = true, FLUSH_ONE_MEMBER = true,
    RECOVER_MEMBER_RECORD = true).* from "./CommitEffects"

  type State = { barrier: str, nativeCommit: bool, worldSelected: bool, outboxRows: int }

  action start = init
  action replay(s: State): bool = any {
    all { s.barrier == "before_compare", prepare(true).then(flush) },
    all { s.barrier == "published", prepare(true).then(flush).then(recordWorld).then(publish) },
    all { s.barrier == "reopened", crash },
  }

  def matches(s: State): bool = and {
    AtomicCommitEffects,
    s.nativeCommit == attempt.native.commit,
    s.worldSelected == attempt.worldSelected,
    s.outboxRows == (if (attempt.native.outbox) 1 else 0),
  }
}
