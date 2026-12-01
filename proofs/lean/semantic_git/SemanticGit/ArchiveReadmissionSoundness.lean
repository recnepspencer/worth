-- proof-mirror: workspaces/worth-query/crates/worth-query-package-archive/src/review_archive/archive_readmit.rs:25-29 sha256:9a12a5f4861cffc0f5f7135929aeb29fedb7ba8b2fed55ebc633948ca8121398
-- proof-mirror: workspaces/worth-query/crates/worth-query-package-archive/src/review_archive.rs:72-90 sha256:95b6935f39e229df4e4fe69faa997ba874c709001c4ecc001815d07634a3997e
/-! The archive verification gate after framing and hashing. Each Boolean is
the exact comparison supplied by the verified wire boundary. -/
namespace SemanticGit.ArchiveReadmissionSoundness

def verify (packet epoch archive : Bool) : Bool :=
  (packet && epoch) && archive

theorem ArchiveReadmissionSound (packet epoch archive : Bool) :
    verify packet epoch archive = true ↔
      packet = true ∧ epoch = true ∧ archive = true := by
  cases packet <;> cases epoch <;> cases archive <;> decide

end SemanticGit.ArchiveReadmissionSoundness
