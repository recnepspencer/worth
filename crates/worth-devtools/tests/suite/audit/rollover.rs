use super::*;
#[test]
fn audit_retry_and_rollover() {
    let dir = TempDir::new("audit");
    let home = ram_home();
    let editor = owner(&home);
    let mut dst = BackupArchive::create(&dir.0).expect("custody");
    let storage = home.storage();
    let base = storage.start_archive(&mut dst, plan()).expect("base");
    storage.activate_archive(&base).expect("activate");
    insert_in(&editor, PUBLIC, "private account", task("record", 5));
    let tip = storage
        .archive_step(&mut dst, 8)
        .expect("archive")
        .acknowledged
        .expect("ack");
    let limits = RecoveryLimits::default();
    let coverage = dst.coverage(tip, limits).expect("coverage");
    let start = coverage
        .anchor_request(None, base.cut.through, A, None)
        .expect("start");
    let end = coverage
        .anchor_request(Some(&start), tip.through(), A, None)
        .expect("end");
    let other = coverage
        .anchor_request(Some(&start), tip.through(), B, None)
        .expect("other");
    let rotate = coverage
        .anchor_request(Some(&end), tip.through(), B, None)
        .expect("rotate");
    assert!(coverage
        .anchor_request(Some(&end), tip.through(), A, None)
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
    assert!(
        storage
            .archive_status()
            .expect("read status")
            .expect("active enrollment")
            .unwitnessed
    );
    observe("fail", 0, pending, -1);
    home.checkpoint().expect("turnover");
    let (closed, later) = storage
        .rotate_archive(
            &mut dst,
            BackupRequest {
                attempt: [4; 32],
                ..plan().request
            },
        )
        .expect("later");
    assert_eq!(closed, tip);
    let retired = storage
        .archive_status()
        .expect("read status")
        .expect("active enrollment")
        .retired_through
        .saturating_sub(base.cut.through);
    observe("rollover", retired, pending, -1);
    let coverage = dst.coverage(tip, limits).expect("coverage");
    let retry = coverage
        .anchor_request(Some(&start), tip.through(), A, None)
        .expect("retry");
    observe("issue", retired, retry == end, -1);
    let rollover = coverage
        .anchor_request(Some(&rotate), tip.through(), B, Some(later.id))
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
    // Same signer, different Home. Substitute the entire signed successor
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
        Err(Error::Audit("broken predecessor", 1))
    ));
    assert!(verify(&foreign, bank_expected()).is_err());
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
        Err(Error::AuditRange { after: 5 })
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
        Err(Error::Audit("competing successor", 1))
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
            assert_eq!(history.summary().signer_transitions(), &[(2, B)]);
            let release = worth_query_host::Home::<crate::suite::fixture::Desk>::directory(
                dir.0.join("absent"),
                worth_query_host::DirectoryMode::ExistingOnly,
                crate::suite::fixture::config(),
            )
            .installed_release([3; 32])
            .expect("release");
            history.replay(&release).expect("replay");
            assert_eq!(
                history
                    .summary()
                    .semantic_replay()
                    .expect("replayed prefix")
                    .point
                    .archive_id(),
                None
            );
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
    insert_in(&editor, PUBLIC, "after rollover", task("next", 6));
    let next = storage
        .archive_step(&mut dst, 8)
        .expect("archive operation");
    assert!(next.unwitnessed);
    let new_tip = next.acknowledged.expect("new receipt");
    assert_eq!(new_tip.base(), later.id);
    let held = storage
        .prune_archive(&mut dst, tip, limits, None)
        .expect("archive operation");
    assert!(held.audit_hold);
    assert!(storage
        .prune_archive(&mut dst, tip, limits, Some(held))
        .is_err());
    assert!(storage.confirm_witness(&switched.request, ID1).is_err());
    let witnessed = storage
        .confirm_witness(&switched.request, ID4)
        .expect("archive operation");
    assert_eq!(witnessed.witnessed_through, Some(tip.through()));
    assert!(witnessed.unwitnessed);
    dst.pin_base(base.id, true).expect("archive operation");
    let pinned = storage
        .prune_archive(&mut dst, tip, limits, None)
        .expect("archive operation");
    assert!(pinned.pinned);
    assert!(storage
        .prune_archive(&mut dst, tip, limits, Some(pinned))
        .is_err());
    dst.pin_base(base.id, false).expect("archive operation");
    let plan = storage
        .prune_archive(&mut dst, tip, limits, None)
        .expect("archive operation");
    storage
        .prune_archive(&mut dst, tip, limits, Some(plan))
        .expect("archive operation");
    assert!(dst.coverage(tip, limits).is_err());
    let fresh = dst.coverage(new_tip, limits).expect("archive operation");
    assert_eq!(
        fresh
            .at_lsn(tip.through())
            .expect("rotation cut")
            .prefix_digest(),
        tip.prefix_digest()
    );
}
