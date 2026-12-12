mod claims;
mod retention;
mod rollover;
mod tamper;
mod vectors;
use super::fixture::{insert_in, owner, ram_home, task, TempDir, PUBLIC};
use vectors::*;
use worth_devtools::{AuditVerifier, Error, ExpectedInterval, TrustedAuditPolicy};
use worth_query_host::{
    ArchivePlan, AuditEvent, AuditInterval, AuditSigner, BackupArchive, BackupRequest, CommitId,
    RecordedAccount, RecoveryLimits, SignedAnchor,
};

const A: AuditSigner = AuditSigner {
    key_id: [9; 32],
    policy_epoch: 1,
};
const B: AuditSigner = AuditSigner {
    key_id: [8; 32],
    policy_epoch: 2,
};
const BANK: &[u8] = include_bytes!("../../../worth-query-host/tests/suite/bank_world/audit.bin");
fn bank_expected() -> ExpectedInterval {
    ExpectedInterval {
        enrollment: BANK_START,
        terminal: BANK_END,
        base_lsn: 13,
        last_lsn: 31,
    }
}
fn pins() -> TrustedAuditPolicy {
    let mut pins = TrustedAuditPolicy::default();
    pins.pin(A, PUBLIC_A).expect("pin");
    pins.pin(B, PUBLIC_B).expect("pin");
    pins
}

#[test]
fn audit_bank_report() {
    // Keep the original signed archive and its Lean and tamper vectors frozen.
    check_bank(BANK, pins(), bank_expected(), PICK);
}

fn check_bank(
    mut package: &[u8],
    trust: TrustedAuditPolicy,
    interval: ExpectedInterval,
    pick: [u8; 32],
) {
    use AuditEvent::{Adopt, Commit, FastForward, Fork, Home, Incarnation, Merge};
    let verified = AuditVerifier::new(trust, RecoveryLimits::default())
        .verify(&mut package, interval)
        .expect("verified");
    let summary = verified.summary();
    assert_eq!(
        (
            summary.base_lsn(),
            summary.last_lsn(),
            summary.publications(),
            summary.unattributed_publications()
        ),
        (13, 31, 18, 9)
    );
    assert!(summary.semantic_replay().is_none());
    assert_eq!(
        verified
            .records()
            .iter()
            .map(|r| r.event)
            .collect::<Vec<_>>(),
        [
            Fork,
            Commit,
            FastForward,
            Fork,
            Commit,
            Adopt,
            Home,
            Fork,
            Commit,
            Commit,
            Home,
            Merge,
            Commit,
            Commit,
            Home,
            Commit,
            Commit,
            Incarnation(2)
        ]
    );
    for p in verified.records() {
        let lsn = p.stamp.seq().get();
        assert_eq!(p.clock, 1_000_000);
        match &p.account {
            RecordedAccount::Recorded(m) => {
                assert_eq!(m.summary, if lsn == 30 { "transfer" } else { "" });
                assert_eq!(
                    m.replayed_from,
                    (lsn == 27).then(|| CommitId::from_bytes(pick))
                );
                assert!(m.bypassed.is_empty());
                assert_eq!(
                    m.approvers
                        .iter()
                        .map(|a| a.to_le_bytes())
                        .collect::<Vec<_>>(),
                    if lsn == 25 { vec![CLERK] } else { vec![] }
                );
            }
            RecordedAccount::Unattributed => {
                assert!(matches!(lsn, 14 | 16 | 17 | 20 | 21 | 24 | 28 | 29 | 31))
            }
        }
    }
    assert!(verified
        .original_payload(verified.summary().base_lsn())
        .is_err());
    assert!(verified.original_payload(u64::MAX).is_err());
    assert!(verified
        .original_payload(29)
        .expect("elevation")
        .windows(15)
        .any(|w| w == b"sealed incident"));
}
fn plan() -> ArchivePlan {
    ArchivePlan {
        archive_id: [1; 32],
        request: BackupRequest {
            attempt: [2; 32],
            deployment: [3; 32],
            limits: RecoveryLimits::default(),
        },
        hold_bytes_cap: 1 << 25,
        max_frames_per_range: 8,
    }
}
