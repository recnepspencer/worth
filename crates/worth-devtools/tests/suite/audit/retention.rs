use super::{plan, A};
use crate::suite::fixture::{
    encode_staged, owner, task, text, AttachSketch, Desk, InsertTask, TempDir,
};
use std::sync::Arc;
use std::time::Duration;
use worth_query_decl::{Ability, Rights, Timestamp};
use worth_query_host::{Acted, Grant, GrantTarget, Run, RunKey, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia, RecoveryLimits};
use worth_query_ops::BackupArchive;

#[test]
fn audit_retains_deleted_branch_retired_keys_and_unattributed_history() {
    let dir = TempDir::new("audit-retention");
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let config = HomeConfig::new(
        crate::suite::fixture::HOME,
        clock.clone(),
        CursorKey::new([7; 32]),
    )
    .birth_key(worth_query_open::BirthKey::new([19; 32]).expect("paired key"));
    let home = worth_query_open::HomeBuilder::<Desk>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .expect("home")
        .0;
    let editor = owner(&home);
    let mut dst = BackupArchive::create(&dir.0).expect("archive");
    let storage = &home;
    let mut policy = plan();
    policy.max_frames_per_range = 256;
    let base = worth_query_ops::OpsHome::new(storage)
        .start_archive(&mut dst, policy)
        .expect("start");
    worth_query_ops::OpsHome::new(storage)
        .activate_archive(&base)
        .expect("active");
    let mut upload = editor.upload_blob().expect("writer");
    upload.push(&[0xa5; 1024]).expect("payload");
    let staged = upload.commit().expect("staged");
    editor
        .act(Run::fresh(AttachSketch {
            name: text("audit blob"),
            staged_bytes: encode_staged(&staged),
        }))
        .and_then(Acted::executed)
        .expect("attach");
    let side = editor.branches().create("unreachable").expect("side");
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"delete"),
            editor.principal(),
            Rights::of(&[Ability::Delete]),
            GrantTarget::Branch(side),
        ))
    })
    .map(|_| ())
    .expect("delete");
    editor.branches().switch(side).expect("side");
    let run = Some(RunKey::windowed(home.clock().expect("clock"), [6; 32]).with_request([7; 32]));
    let insert = |run| {
        let item = task("item", 1);
        let request = Run::fresh(InsertTask {
            hidden: false,
            summary: Some(text("deleted side")),
            title: item.title,
            budget: item.budget,
        });
        let request = match run {
            Some(key) => request.with_request_key(key),
            None => request,
        };
        editor.act(request)
    };
    insert(run).and_then(Acted::executed).expect("keyed");
    clock.advance(Duration::from_secs(60)).expect("advance");
    assert_eq!(
        worth_query_ops::OpsHome::new(storage)
            .retire_keyed_runs(Duration::from_secs(30))
            .expect("retire"),
        1
    );
    assert!(matches!(
        insert(run),
        Err(ref err) if err.code() == "HOST_IDEMPOTENCY_UNKNOWN"
    ));
    for _ in 0..1025 {
        insert(None).and_then(Acted::executed).expect("commit");
    }
    editor.branches().switch(MAIN).expect("main");
    editor.branches().delete("unreachable").expect("deleted");
    for i in 0..257u64 {
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(&i.to_le_bytes()),
                editor.principal(),
                Rights::of(&[Ability::Read]),
                GrantTarget::Branch(MAIN),
            ))
        })
        .map(|_| ())
        .expect("grant");
    }
    let mut tip = worth_query_ops::OpsHome::new(storage)
        .archive_status()
        .expect("status")
        .expect("active")
        .acknowledged
        .expect("ack");
    loop {
        let next = worth_query_ops::OpsHome::new(storage)
            .archive_step(&mut dst, 256)
            .expect("step")
            .acknowledged
            .expect("ack");
        if next == tip {
            break;
        }
        tip = next;
    }
    worth_query_ops::OpsHome::new(&home)
        .checkpoint()
        .expect("retired WAL");
    let coverage = dst
        .coverage(tip, RecoveryLimits::default())
        .expect("complete");
    let start = coverage
        .anchor_request(None, base.cut.through, A, None)
        .expect("start");
    let end = coverage
        .anchor_request(Some(&start), tip.through(), A, None)
        .expect("tip");
    use super::vectors::{LONG_ID0, LONG_ID1, LONG_SIG0, LONG_SIG1, RETAINED_KEY};
    use worth_devtools::{AuditVerifier, ExpectedInterval, TrustedAuditPolicy};
    use worth_query_ops::{AuditInterval, RecordedAccount, SignedAnchor};
    // Distinguish archive drift from a failure to verify the detached signatures.
    assert_eq!(start.id(), LONG_ID0, "enrollment anchor changed");
    assert_eq!(end.id(), LONG_ID1, "retained history changed");
    let anchors = vec![
        SignedAnchor {
            request: start,
            signatures: vec![LONG_SIG0],
        },
        SignedAnchor {
            request: end,
            signatures: vec![LONG_SIG1],
        },
    ];
    let mut bytes = Vec::new();
    coverage
        .export_audit(
            AuditInterval {
                anchors,
                rollovers: vec![],
            },
            &mut bytes,
        )
        .expect("complete");
    let mut pins = TrustedAuditPolicy::default();
    pins.pin(A, RETAINED_KEY).expect("pin");
    let expected = ExpectedInterval {
        enrollment: LONG_ID0,
        terminal: LONG_ID1,
        base_lsn: 5,
        last_lsn: 1295,
    };
    let verifier = AuditVerifier::new(pins, RecoveryLimits::default());
    let history = verifier
        .verify(&mut bytes.as_slice(), expected)
        .expect("authenticated");
    assert_eq!(history.summary().publications(), 1290);
    assert!(history.summary().unattributed_publications() > 256);
    assert_eq!(
        history
            .records()
            .iter()
            .filter(
                |p| matches!(&p.account,RecordedAccount::Recorded(m) if m.summary=="deleted side")
            )
            .count(),
        1026
    );
    let at = bytes
        .windows(1024)
        .position(|b| b == [0xa5; 1024])
        .expect("chunk");
    *bytes.get_mut(at).expect("byte") ^= 1;
    assert!(verifier.verify(&mut bytes.as_slice(), expected).is_err());
}
