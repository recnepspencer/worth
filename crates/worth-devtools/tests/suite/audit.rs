mod claims;
mod effects;
mod retention;
mod tamper;
mod vectors;
use super::fixture::{insert_in, owner, ram_home, task, TempDir, PUBLIC};
use vectors::*;
use worth_devtools::{AuditVerifier, Error, ExpectedInterval, TrustedAuditPolicy};
use worth_query_host::CommitId;
use worth_query_open::RecoveryLimits;
use worth_query_ops::{
    ArchivePlan, AuditEvent, AuditInterval, AuditSigner, BackupArchive, BackupRequest,
    RecordedAccount, SignedAnchor,
};

const A: AuditSigner = AuditSigner {
    key_id: [9; 32],
    policy_epoch: 1,
};
const B: AuditSigner = AuditSigner {
    key_id: [8; 32],
    policy_epoch: 2,
};
const BANK: &[u8] = include_bytes!("../../../worth-query-open/tests/suite/bank_world/audit.bin");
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
    pins.pin(RETRY_A, ROLLOVER_A).expect("pin");
    pins.pin(RETRY_B, ROLLOVER_B).expect("pin");
    pins
}

#[test]
fn audit_bank_report() {
    // The Bank's signed archive, with its Lean and tamper vectors.
    check_bank(BANK, pins(), bank_expected(), PICK, b"page the owner");
}

#[test]
fn scoped_births_preserve_every_audited_bank_event() {
    let mut trust = TrustedAuditPolicy::default();
    trust.pin(A, SCOPED_PUBLIC).expect("pin");
    let interval = ExpectedInterval {
        enrollment: SCOPED_START,
        terminal: SCOPED_END,
        ..bank_expected()
    };
    check_bank(
        include_bytes!("../../../worth-query-open/tests/suite/bank_world/scoped_births.bin"),
        trust,
        interval,
        SCOPED_PICK,
        &SCOPED_NOTICE_PAYLOAD,
    );
}

fn check_bank(
    mut package: &[u8],
    trust: TrustedAuditPolicy,
    interval: ExpectedInterval,
    pick: [u8; 32],
    expected_payload: &[u8],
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
        (13, 31, 18, 8)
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
                assert!(matches!(lsn, 14 | 16 | 17 | 20 | 21 | 24 | 28 | 31))
            }
            RecordedAccount::Elevated(by) => {
                assert_eq!((lsn, by.to_le_bytes()), (29, CLERK));
            }
        }
    }
    effects::the_bank_exports_every_effect(&verified, expected_payload);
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

#[test]
fn audit_retry_and_rollover() {
    let dir = TempDir::new("audit");
    let home = ram_home();
    let editor = owner(&home);
    let mut dst = BackupArchive::create(&dir.0).expect("custody");
    let storage = &home;
    let base = worth_query_ops::OpsHome::new(storage)
        .start_archive(&mut dst, plan())
        .expect("base");
    worth_query_ops::OpsHome::new(storage)
        .activate_archive(&base)
        .expect("activate");
    insert_in(&editor, PUBLIC, "private account", task("record", 5));
    let tip = worth_query_ops::OpsHome::new(storage)
        .archive_step(&mut dst, 8)
        .expect("archive")
        .acknowledged
        .expect("ack");
    let limits = RecoveryLimits::default();
    let coverage = dst.coverage(tip, limits).expect("coverage");
    let start = coverage
        .anchor_request(None, base.cut.through, RETRY_A, None)
        .expect("start");
    let end = coverage
        .anchor_request(Some(&start), tip.through(), RETRY_A, None)
        .expect("end");
    let other = coverage
        .anchor_request(Some(&start), tip.through(), RETRY_B, None)
        .expect("other");
    let rotate = coverage
        .anchor_request(Some(&end), tip.through(), RETRY_B, None)
        .expect("rotate");
    assert!(coverage
        .anchor_request(Some(&end), tip.through(), RETRY_A, None)
        .is_err());
    let finish = SignedAnchor {
        request: end.clone(),
        signatures: vec![SIG1A],
    };
    let first = SignedAnchor {
        request: start.clone(),
        signatures: vec![SIG0A],
    };
    let mut trace = Vec::new();
    let ack = tip.through() - base.cut.through;
    let mut observe = |op: &str, retired: u64, pending: bool, verified: i32| {
        trace.push(format!(r#"    {{ "op": "{op}", "archived": {ack}, "retired": {retired}, "pending": {pending}, "verified": {verified} }}"#));
    };
    observe("archive", 0, false, -1);
    observe("issue", 0, end.id() == ID1, -1);
    let mut refused = Vec::new();
    let pending = coverage
        .export_audit(
            AuditInterval {
                anchors: vec![
                    first.clone(),
                    SignedAnchor {
                        request: end.clone(),
                        signatures: vec![],
                    },
                ],
                rollovers: vec![],
            },
            &mut refused,
        )
        .is_err();
    observe("fail", 0, pending, -1);
    worth_query_ops::OpsHome::new(&home)
        .checkpoint()
        .expect("turnover");
    let later = worth_query_ops::OpsHome::new(storage)
        .backup(
            &mut dst,
            BackupRequest {
                attempt: [4; 32],
                ..plan().request
            },
        )
        .expect("later");
    let retired = later.cut.through - base.cut.through;
    observe("rollover", retired, pending, -1);
    let coverage = dst.coverage(tip, limits).expect("coverage");
    let retry = coverage
        .anchor_request(Some(&start), tip.through(), RETRY_A, None)
        .expect("retry");
    observe("issue", retired, retry == end, -1);
    let rollover = coverage
        .anchor_request(Some(&rotate), tip.through(), RETRY_B, Some(later.id))
        .expect("roll");
    for (r, id) in [&start, &end, &other, &rotate, &rollover]
        .into_iter()
        .zip([ID0, ID1, ID2, ID3, ID4])
    {
        assert_eq!(r.id(), id);
    }
    let export = |anchors, rollovers| {
        let mut bytes = Vec::new();
        coverage
            .export_audit(AuditInterval { anchors, rollovers }, &mut bytes)
            .expect("export");
        bytes
    };
    let expected = ExpectedInterval {
        enrollment: ID0,
        terminal: ID1,
        base_lsn: base.cut.through,
        last_lsn: tip.through(),
    };
    let verifier = AuditVerifier::new(pins(), limits);
    let verify = |bytes: &[u8], e| verifier.verify(&mut &bytes[..], e);
    let older = export(vec![first.clone()], vec![]);
    verify(
        &older,
        ExpectedInterval {
            terminal: ID0,
            last_lsn: base.cut.through,
            ..expected
        },
    )
    .expect("own end");
    observe(
        "older",
        retired,
        pending,
        if verify(&older, expected).is_err() {
            -1
        } else {
            0
        },
    );
    // Both signers are trusted. Substitute the entire signed successor
    // without changing any length, then splice a foreign range descriptor.
    let mut splice = export(vec![first.clone(), finish.clone()], vec![]);
    let mut foreign = BANK.to_vec();
    let (ours, theirs) = (
        splice.get_mut(763..1193).expect("terminal"),
        foreign.get_mut(763..1193).expect("Bank terminal"),
    );
    ours.swap_with_slice(theirs);
    assert!(matches!(
        verify(&splice, expected),
        Err(Error::Audit(
            "broken predecessor",
            worth_devtools::AuditLocation::Anchor(1)
        ))
    ));
    assert!(matches!(
        verify(&foreign, bank_expected()),
        Err(Error::Audit(
            "broken predecessor",
            worth_devtools::AuditLocation::Anchor(1)
        ))
    ));
    splice
        .get_mut(763..1193)
        .expect("restore")
        .swap_with_slice(foreign.get_mut(763..1193).expect("restore"));
    splice
        .get_mut(1193..1534)
        .expect("range")
        .copy_from_slice(BANK.get(1193..1534).expect("foreign range"));
    assert!(matches!(
        verify(&splice, expected),
        Err(Error::Audit(
            "invalid audit range",
            worth_devtools::AuditLocation::Range { after: 5 }
        ))
    ));
    let bytes = export(vec![first.clone(), finish.clone(), finish.clone()], vec![]);
    tamper::schedules(&older, &bytes, expected);
    let report = verify(&bytes, expected).expect("idempotent");
    observe(
        "sign",
        retired,
        report.summary().interval().terminal != ID1,
        -1,
    );
    observe(
        "verify",
        retired,
        false,
        i32::try_from(report.summary().publications()).expect("count"),
    );
    let produced = format!(
        "{{\n  \"vars\": [\"s\"],\n  \"states\": [\n    {{}},\n{}\n  ]\n}}\n",
        trace.join(",\n")
    );
    let path = "../../proofs/quint/store/audit.itf.json";
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(path, &produced).expect("trace");
    }
    assert_eq!(
        produced,
        std::fs::read_to_string(path).expect("committed trace")
    );
    let rival = SignedAnchor {
        request: other,
        signatures: vec![SIG2A, SIG2B],
    };
    let alternative = export(vec![first.clone(), rival], vec![]);
    let mut fork = bytes;
    fork.splice(
        1193..1623,
        alternative
            .get(763..1257)
            .expect("rotation")
            .iter()
            .copied(),
    );
    assert!(matches!(
        verify(&fork, expected),
        Err(Error::Audit(
            "competing successor",
            worth_devtools::AuditLocation::Anchor(1)
        ))
    ));
    let mut rotation = SignedAnchor {
        request: rotate,
        signatures: vec![SIG3A, SIG3B],
    };
    let switched = SignedAnchor {
        request: rollover,
        signatures: vec![SIG4B],
    };
    let window = ExpectedInterval {
        terminal: ID4,
        ..expected
    };
    for valid in [true, false] {
        let bytes = export(
            vec![
                first.clone(),
                finish.clone(),
                rotation.clone(),
                switched.clone(),
                finish.clone(), // delayed retry after key and base rollover
            ],
            vec![later.id],
        );
        let result = verify(&bytes, window);
        if valid {
            let mut history = result.expect("dual signature");
            assert_eq!(history.summary().signer_transitions(), &[(2, RETRY_B)]);
            let release = worth_query_open::HomeBuilder::<super::fixture::Desk>::directory(
                dir.0.join("absent"),
                worth_query_open::DirectoryMode::ExistingOnly,
                super::fixture::config(),
            )
            .installed_release([3; 32])
            .expect("release");
            history.replay(&release).expect("replay");
            assert_eq!(
                history
                    .summary()
                    .semantic_replay()
                    .expect("inspected")
                    .applied,
                1
            );
        } else {
            assert!(result.is_err());
        }
        rotation.signatures.reverse();
    }
    rotation.signatures = vec![SIG3B];
    assert!(verify(
        &export(vec![first, finish, rotation], vec![]),
        ExpectedInterval {
            terminal: ID3,
            ..expected
        }
    )
    .is_err());
}
