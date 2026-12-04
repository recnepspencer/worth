module OmitsDeclaredRecord {
  import CommitEffects(STAGE_DECLARED_RECORD = false, FLUSH_ONE_MEMBER = true,
    RECOVER_MEMBER_RECORD = true).* from "./CommitEffects"
}

module FlushesRecordSeparately {
  import CommitEffects(STAGE_DECLARED_RECORD = true, FLUSH_ONE_MEMBER = false,
    RECOVER_MEMBER_RECORD = true).* from "./CommitEffects"
}

module DropsRecordOnReopen {
  import CommitEffects(STAGE_DECLARED_RECORD = true, FLUSH_ONE_MEMBER = true,
    RECOVER_MEMBER_RECORD = false).* from "./CommitEffects"
}
