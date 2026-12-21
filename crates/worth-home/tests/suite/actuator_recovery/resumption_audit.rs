//! What an auditor reads of a probe an operator resumed.
use super::*;
use worth_home::{
    inspect_prefix, publication_records, AuditEffect, AuditEvent, ProbeResumption, RecordedAccount,
};
use worth_store::{ArchivePlan, BackupArchive, BackupRequest, DirectoryMode, RecoveryLimits};

#[test]
fn an_archive_exports_a_resumed_probe_beside_the_effects_it_sends() {
    let clock = clock();
    let sec = Duration::from_secs(1);
    let policy = EffectRetry::new(sec, sec, 1, 1, sec, sec).unwrap();
    let home = Home::open(
        RamMedia::new(&RamDisk::new()),
        schema(),
        config(&clock).effect_retry(policy),
    )
    .unwrap()
    .0;
    let effect = enqueue(&home, 9);
    let lost = Adapter(
        |_: &Dispatch<'_>| Sent::Uncertain,
        |_: &Probe<'_>| Answer::StillUncertain,
    );
    home.drive_effects(&lost, 1).unwrap();
    advance(&clock, &home);
    assert_eq!(home.drive_effects(&lost, 1).unwrap().reconciled, 1);
    let exhausted = home.effect(effect).unwrap();
    assert_eq!(exhausted.disposition(), Status::ProbeExhausted);

    let limits = RecoveryLimits::default();
    let (deployment, release) = ([2; 32], [3; 32]);
    let plan = ArchivePlan {
        archive_id: [4; 32],
        hold_bytes_cap: 1 << 20,
        max_frames_per_range: 16,
        request: BackupRequest {
            attempt: [5; 32],
            deployment,
            limits,
        },
    };
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let base = home.start_archive(&mut archive, plan, release).unwrap();
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    let resumed = home.resume_probe(effect, 1).unwrap();
    enqueue(&home, 10);
    let tip = home
        .archive_step(&mut archive, 16)
        .unwrap()
        .acknowledged
        .unwrap();
    let chain = archive.verify_chain(tip, limits).unwrap();

    let publications = publication_records(&chain)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let [resumption, send] = publications.as_slice() else {
        panic!("{} publications", publications.len());
    };
    assert_eq!(
        (resumption.stamp, resumption.event),
        (resumed.stamp(), AuditEvent::Home)
    );
    assert!(matches!(resumption.account, RecordedAccount::Unattributed));
    assert_eq!(
        resumption.effects,
        [AuditEffect::ProbeResumed(ProbeResumption {
            effect,
            generation: 1,
            revision: exhausted.revision(),
            resumed: home.clock().unwrap(),
        })]
    );
    assert_eq!(send.effects, [AuditEffect::Outbound(intent(10))]);

    // The ledger holds it as an audit that is no elevation, so a restore
    // checking every row accepts it.
    let recorded = home.effect(resumed.effects()[0]).unwrap();
    assert!(matches!(
        AuditEffect::of(recorded.intent()),
        Ok(AuditEffect::ProbeResumed(_))
    ));
    inspect_prefix(
        &chain,
        chain.point(tip.through()).unwrap(),
        base.cut.home,
        (deployment, release),
        &schema(),
        limits,
    )
    .unwrap();
}

/// An operation number is the audit's kind, never its subject: the
/// resumption of effect 1 reads back as that resumption, not as the
/// elevation audit that shares the number 1.
#[test]
fn a_resumed_probe_of_any_effect_reads_back_as_a_resumption() {
    for effect in [0, 1, 2, u64::MAX] {
        let resumption = AuditEffect::ProbeResumed(ProbeResumption {
            effect,
            generation: 1,
            revision: 1,
            resumed: worth_value::Timestamp::from_unix_micros(7),
        });
        let intent = resumption.clone().intent().unwrap();
        assert_eq!(AuditEffect::of(&intent).unwrap(), resumption);
    }
}
