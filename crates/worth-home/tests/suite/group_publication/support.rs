//! One last unit, two competing compare-and-set decisions, a snapshot read
//! and an unchanged answer fenced on the private prefix. Even a read that
//! writes nothing is judged on the prefix it would publish behind, so it
//! too needs the winner's support.
use super::*;
use worth_id::Stamp;
use worth_store::{ArchivePlan, BackupArchive, BackupRequest, DirectoryMode, RecoveryLimits};

#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Covered,
    Rejected,
    Spill,
    Sync,
    Manifest,
    LostReply,
}

#[test]
fn a_private_refusal_and_unchanged_fence_require_the_winners_support() {
    for end in [
        End::Covered,
        End::Rejected,
        End::Spill,
        End::Sync,
        End::Manifest,
        End::LostReply,
    ] {
        experiment(end);
    }
}

fn experiment(end: End) {
    let gate = Arc::new(Gate::default());
    let disk = RamDisk::new();
    let media = GatedMedia::new(&disk, Gated::Manifest, &gate);
    let mut cfg = config(&clock());
    if end == End::Spill {
        let budget =
            worth_store::StorageBudgetEnvelope::new(64 << 20, 16 << 20, 16 << 20, 0).unwrap();
        cfg = cfg.cache_pool(worth_store::SharedCachePool::new(budget));
    }
    let home = Home::open_shared(media.clone(), schema(), cfg).unwrap().0;
    let unit = principal(60);
    let other = principal(61);
    home.act(MAIN, |tx| {
        tx.put_record(unit, vec![Value::UInt(1)])?;
        tx.put_record(other, vec![Value::UInt(7)])
    })
    .unwrap();
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    if end == End::Rejected {
        let plan = ArchivePlan {
            archive_id: [4; 32],
            hold_bytes_cap: 8192,
            max_frames_per_range: 16,
            request: BackupRequest {
                attempt: [5; 32],
                deployment: [2; 32],
                limits: RecoveryLimits::default(),
            },
        };
        let base = home.start_archive(&mut archive, plan, [3; 32]).unwrap();
        worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    }
    let leader = pause(&home, &gate);
    let start = home.last_lsn();
    let take = || {
        let mut tx = home.begin(MAIN, None).unwrap();
        assert_eq!(tx.record(unit).unwrap(), Some(vec![Value::UInt(1)]));
        tx.put_record(unit, vec![Value::UInt(0)]).unwrap();
        tx
    };
    let mut a = take();
    a.put_record(principal(62), vec![Value::text("x".repeat(8192))])
        .unwrap();
    let a = enqueue(&home, a);
    let b = enqueue(&home, take());
    let mut c = home.begin(MAIN, None).unwrap();
    assert_eq!(c.record(other).unwrap(), Some(vec![Value::UInt(7)]));
    let c = enqueue(&home, c);
    let mut d = home.begin(MAIN, None).unwrap();
    d.expect_head(&home.expected_head(MAIN).unwrap()).unwrap();
    let d = enqueue(&home, d);
    match end {
        End::Spill => media.fail_next(MediaOp::Append, Storage::ArchivePressure),
        End::Sync => media.fail_next(MediaOp::Sync, Storage::Crashed),
        End::Manifest => media.fail_next(MediaOp::AtomicReplace, Storage::Crashed),
        End::LostReply => media
            .lose_manifest_reply
            .store(true, std::sync::atomic::Ordering::SeqCst),
        End::Covered | End::Rejected => {}
    }
    gate.release();
    assert!(leader.finish("leader").is_committed());
    let (a, b, c, d) = (
        a.finish("winner"),
        b.finish("racing CAS"),
        c.finish("snapshot read"),
        d.finish("fenced read"),
    );
    if end == End::Covered {
        assert_eq!(c.into_result().unwrap().stamp(), Stamp::ZERO);
        let receipt = a.into_result().unwrap();
        assert_eq!(
            receipt.stamp(),
            Stamp::new(home.epoch(), worth_id::CommitSeq::new(start.get() + 1))
        );
        assert!(matches!(
            b,
            CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
        ));
        assert_eq!(d.into_result().unwrap().stamp(), Stamp::ZERO);
    } else {
        for dependent in [b, c, d] {
            assert!(
                matches!(
                    dependent,
                    CommitOutcome::ProvenNoEffect(Error::DecisionUnavailable)
                ),
                "{end:?} {dependent:?}"
            );
        }
        if end == End::Rejected {
            assert!(matches!(
                a,
                CommitOutcome::ProvenNoEffect(Error::Store(Storage::ArchivePressure))
            ));
            assert_eq!(home.last_lsn(), start);
            home.end_archive([4; 32], worth_store::ArchiveEnd::BreakCoverage)
                .unwrap();
            home.act(MAIN, |tx| tx.set_principal(principal(69), true))
                .unwrap();
        } else {
            assert!(matches!(a, CommitOutcome::Indeterminate(_)));
            assert!(matches!(a.into_result(), Err(Error::OutcomeUnknown(_))));
        }
        assert_eq!(
            home.home_records().unwrap().get(unit).unwrap(),
            Some(vec![Value::UInt(1)])
        );
    }
    drop(home);
    drop(media);
    disk.crash();
    let again = Home::open(RamMedia::new(&disk), schema(), config(&clock()))
        .unwrap()
        .0;
    let survived = matches!(end, End::Covered | End::Manifest | End::LostReply);
    assert_eq!(
        again.home_records().unwrap().get(unit).unwrap(),
        Some(vec![Value::UInt(u64::from(!survived))]),
        "{end:?}"
    );
}
