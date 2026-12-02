-- proof-mirror: workspaces/worth-query/crates/worth-query-package-archive/src/review_archive/archive_readmit.rs:25-29 sha256:9a12a5f4861cffc0f5f7135929aeb29fedb7ba8b2fed55ebc633948ca8121398
-- proof-mirror: workspaces/worth-query/crates/worth-query-package-archive/src/review_archive.rs:78-96 sha256:95b6935f39e229df4e4fe69faa997ba874c709001c4ecc001815d07634a3997e
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/home_branch_custody/archive_readmit/bind_audit.rs:25-25 sha256:cac94c692c80079d1f34dabe202c4c04214622737f3796adcc8730a6912aa3cf
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/home_branch_custody/ledger_check.rs:85-99 sha256:9223af5eca81a9240cfcbb91ee370893cd882662a8b02bd67571eb283e9f573a
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/home_branch_custody/ledger.rs:192-207 sha256:1f159a43f15413bcba24ccfb91766b5fb47e9f383b8d17ca5a13d862436317d1
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/home_branch_custody/ledger_check.rs:85-99 sha256:9223af5eca81a9240cfcbb91ee370893cd882662a8b02bd67571eb283e9f573a
/-! The archive verification gate after framing and hashing. Each Boolean is
the exact comparison supplied by the verified wire boundary. -/
namespace SemanticGit.ArchiveReadmissionSoundness

def verify (packet epoch archive : Bool) : Bool :=
  (packet && epoch) && archive

theorem ArchiveReadmissionSound (packet epoch archive : Bool) :
    verify packet epoch archive = true ↔
      packet = true ∧ epoch = true ∧ archive = true := by
  cases packet <;> cases epoch <;> cases archive <;> decide

def bindAudit (valid principal revision : Bool) : Bool :=
  valid && principal && revision

theorem BoundAuditMatchesSettlement (valid principal revision : Bool) :
    bindAudit valid principal revision = true ↔
      valid = true ∧ principal = true ∧ revision = true := by
  cases valid <;> cases principal <;> cases revision <;> decide

/-- An imported review is recorded only with its own audit, one side for each
of its conflicts, and the digest its archive sealed. -/
def admitImport (audit resolves sealed : Bool) : Bool :=
  audit && resolves && sealed

theorem ImportedReviewCarriesItsAudit (valid principal revision resolves sealed : Bool) :
    admitImport (bindAudit valid principal revision) resolves sealed = true ↔
      valid = true ∧ principal = true ∧ revision = true ∧ resolves = true ∧ sealed = true := by
  cases valid <;> cases principal <;> cases revision <;> cases resolves <;> cases sealed <;> decide

end SemanticGit.ArchiveReadmissionSoundness
