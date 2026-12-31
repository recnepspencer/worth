use super::*;

#[test]
fn upload_custody_and_reclaim_limits_advance_on_separate_turns() {
    use worth_query_host::TickSpan;
    use worth_query_open::MaintenancePolicy;
    let time = clock();
    let policy = MaintenancePolicy {
        upload_custody: TickSpan::from_secs(2).unwrap(),
        expired_uploads: std::num::NonZeroUsize::MIN,
        cadence: TickSpan::from_secs(2).unwrap(),
        continuation: TickSpan::from_millis(5).unwrap(),
        blobs: ReclaimLimits::new(1, u64::MAX),
        ..Default::default()
    };
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config_at(time.clone()).maintenance(policy),
    );
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    for byte in 0..3 {
        upload(&owner, &[byte]);
    }
    let mut work = worth_query_ops::OpsHome::new(&home)
        .home_work(|| {})
        .unwrap();
    let never = |error: &Error| panic!("{error}");
    assert!(work.advance(None, &never).unwrap().is_empty());
    time.advance(Duration::from_millis(1999)).unwrap();
    assert_eq!(sweep(&home).objects_removed, 0);
    time.advance(Duration::from_millis(1)).unwrap();
    let (job, run) = work.advance(None, &never).unwrap().pop().unwrap();
    work.complete(job, run(), &never).unwrap();
    assert!(work.advance(None, &never).unwrap().is_empty());
    assert_eq!(
        work.wake_in(home.clock().unwrap()),
        Some(Duration::from_millis(5))
    );
    let second = sweep(&home);
    assert!(second.more_remaining);
    assert_eq!(second.objects_removed, 1);
    assert_eq!(second.chunks_removed, 2);
    let last = sweep(&home);
    assert!(!last.more_remaining);
    assert_eq!(last.objects_removed, 1);
}

#[test]
fn a_foreground_commit_does_not_accelerate_an_oversized_blob_retry() {
    use super::super::fixture::ParkedReads;
    use worth_query_host::TickSpan;
    use worth_query_open::MaintenancePolicy;

    let time = clock();
    let policy = MaintenancePolicy {
        blobs: ReclaimLimits::new(64, 1),
        cadence: TickSpan::from_secs(2).unwrap(),
        ..Default::default()
    };
    let (media, parked) = ParkedReads::of(&RamDisk::new(), |_, _| false);
    let home = open_on(media, config_at(time.clone()).maintenance(policy));
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    let garbage = upload(&owner, b"larger than the deletion budget");
    worth_query_host::BlobUpload::abort_staged(&owner, garbage).unwrap();
    let mut work = worth_query_ops::OpsHome::new(&home)
        .home_work(|| {})
        .unwrap();
    let never = |error: &Error| panic!("{error}");
    assert!(work.advance(None, &never).unwrap().is_empty());
    time.advance(Duration::from_secs(2)).unwrap();
    let (job, run) = work.advance(None, &never).unwrap().pop().unwrap();
    parked.park_next_page_write();
    let result = std::thread::scope(|scope| {
        let collecting = scope.spawn(run);
        parked.arrived();
        let edit = owner.act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertVault {
                    scope: None,
                    label: text("v"),
                }],
            },
        }));
        parked.resume();
        edit.and_then(Acted::executed).unwrap();
        collecting.join().unwrap()
    });
    work.complete(job, result, &never).unwrap();
    assert!(work.advance(None, &never).unwrap().is_empty());
    assert_eq!(
        work.wake_in(home.clock().unwrap()),
        Some(Duration::from_secs(2))
    );
    let blocked = worth_query_ops::OpsHome::new(&home)
        .reclaim_within_budget(policy.blobs)
        .unwrap();
    assert!(blocked.more_remaining);
    assert_eq!((blocked.objects_removed, blocked.chunks_removed), (0, 0));
    assert_eq!(sweep(&home).objects_removed, 1);
}

#[test]
fn retiring_empty_uploads_alone_resumes_until_custody_is_clear() {
    use worth_query_host::TickSpan;
    use worth_query_open::MaintenancePolicy;
    let time = clock();
    let policy = MaintenancePolicy {
        upload_custody: TickSpan::from_secs(2).unwrap(),
        expired_uploads: std::num::NonZeroUsize::MIN,
        cadence: TickSpan::from_secs(2).unwrap(),
        ..Default::default()
    };
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config_at(time.clone()).maintenance(policy),
    );
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    // Neither parked writer has produced an object or a chunk.
    for _ in 0..2 {
        drop(owner.upload_blob().unwrap());
    }
    let mut work = worth_query_ops::OpsHome::new(&home)
        .home_work(|| {})
        .unwrap();
    let never = |error: &Error| panic!("{error}");
    assert!(work.advance(None, &never).unwrap().is_empty());
    let cadence = Duration::from_secs(2);
    let delay = Duration::from_millis(1);
    for (elapsed, next) in [(cadence, delay), (delay, cadence)] {
        time.advance(elapsed).unwrap();
        let (job, run) = work.advance(None, &never).unwrap().pop().unwrap();
        work.complete(job, run(), &never).unwrap();
        assert!(work.advance(None, &never).unwrap().is_empty());
        assert_eq!(work.wake_in(home.clock().unwrap()), Some(next));
    }
}
