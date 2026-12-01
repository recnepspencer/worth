-- proof-mirror: workspaces/worth-query/crates/worth-query-package-archive/src/review_archive/archive_readmit.rs:25-29 sha256:9a12a5f4861cffc0f5f7135929aeb29fedb7ba8b2fed55ebc633948ca8121398
-- proof-mirror: workspaces/worth-query/crates/worth-query-package-archive/src/review_archive.rs:78-96 sha256:95b6935f39e229df4e4fe69faa997ba874c709001c4ecc001815d07634a3997e
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/home_branch_custody/archive_readmit/bind_audit.rs:25-25 sha256:cac94c692c80079d1f34dabe202c4c04214622737f3796adcc8730a6912aa3cf
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/home_branch_custody/ledger_check.rs:77-91 sha256:747af60b9510d681c6ff1ce86e46e7a723393b6350ffbf6520ba618e81b758d0
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/home_branch_custody/ledger.rs:156-171 sha256:98c518596acf05dbdf0d55aa29dcc9ec87efa4176788f28c0eafb7bc6fc5ad8b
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

end SemanticGit.ArchiveReadmissionSoundness
