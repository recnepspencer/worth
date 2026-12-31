// Assumptions & Code-Path Map
// System guarantee: WitnessedExtendsExpected. A checkpoint may retire
// acknowledged WAL while the independently retained archive is unsigned.
// Only a signature on the independently selected successor closes the hold.
// Modeled Rust paths: Store::acknowledge
// (crates/worth-store/src/archive/lifecycle.rs), Store::checkpoint
// (crates/worth-store/src/checkpoint.rs), Coverage::export_audit
// (crates/worth-query-runtime/src/core/backup.rs), AuditVerifier::verify (devtools
// crates/worth-devtools/src/audit.rs). One range, enrollment id 0 and successor id
// 1. External signing failure is withholding the signature. Reissue must return
// the same request. Trace observes the relative prefix and verification result.
// Assumptions: custody keeps the archive, pins and expected end separately
// (TrustsPackage drops that comparison). Signatures and digests abstracted as ids.
// Unmodeled Rust paths: frame and blob codecs, key rotation, physical custody,
// crash recovery, and multiple ranges (see ContinuousArchive).
//
// Rust witnesses:
//   crates/worth-devtools/tests/suite/audit.rs::audit_retry_and_rollover
module WitnessedAudit {
  const trustsPackage: bool
  type State = { archived: int, retired: int, pending: bool, failed: bool,
    signed: int, expected: int, verified: int }
  var s: State
  action init = s' = { archived: 0, retired: 0, pending: false, failed: false,
    signed: 0, expected: 1, verified: -1 }
  action archive = s' = { ...s, archived: 1 }
  action issue = all { s.archived == 1, s.signed == 0, s' = { ...s, pending: true } }
  action outage = all { s.pending, s' = { ...s, failed: true } }
  action rollover = s' = { ...s, retired: s.archived }
  action endorse = all { s.pending, s' = { ...s, pending: false, signed: s.archived } }
  action examine(tip: int): bool = all {
    tip <= s.signed,
    s' = { ...s, verified: if (trustsPackage or tip == s.expected) tip else -1 },
  }
  action step = any { archive, issue, outage, rollover, endorse, examine(0), examine(1) }
  val WitnessedExtendsExpected = and {
    s.retired <= s.archived, s.signed <= s.archived,
    s.pending implies s.signed < s.archived,
    s.verified >= 0 implies (s.verified == s.expected and s.verified <= s.signed),
  }
  val witnessRolloverPending = s.retired == 1 and s.pending and s.failed
}

module WitnessedAuditTrace {
  import WitnessedAudit(trustsPackage = false).*
  type Observation = { op: str, archived: int, retired: int, pending: bool, verified: int }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "archive", archive }, all { o.op == "issue", issue },
    all { o.op == "fail", outage }, all { o.op == "rollover", rollover },
    all { o.op == "sign", endorse }, all { o.op == "older", examine(0) },
    all { o.op == "verify", examine(1) },
  }
  def matches(o: Observation): bool = WitnessedExtendsExpected and
    o.archived == s.archived and o.retired == s.retired and
    o.pending == s.pending and o.verified == s.verified
}
