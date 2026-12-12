use super::*;
use worth_id::HomeId;
use worth_relational::HomeConfig;
use worth_store::{AuditSigner, RangeReceipt, StoreSource};

fn check_points(dst: &BackupArchive, tip: RangeReceipt, expected: &[(BlobId, &[u8])]) {
    let limits = RecoveryLimits::default();
    let chain = dst.verify_chain(tip, limits).unwrap();
    let first = chain.base().receipt().cut.through;
    assert_eq!(tip.through() - first + 1, expected.len() as u64);
    for (lsn, &(id, bytes)) in (first..).zip(expected) {
        let point = chain.point(lsn).unwrap();
        let (child, report) = Home::restore(
            StoreSource::Shared(Arc::new(RamMedia::new(&RamDisk::new()))),
            schema(),
            HomeConfig::new(HomeId::from_bytes([8; 16]), clock()),
            (point.home(), [2; 32], [3; 32]),
            (&chain, point, limits),
        )
        .unwrap();
        assert_eq!(report.applied, lsn - first);
        assert_eq!(
            child.home_records().unwrap().get(principal(3)).unwrap(),
            Some(vec![reference(id)])
        );
        assert_eq!(child.store().blobs().read_all(id).unwrap(), bytes);
    }
}

#[test]
fn prune_removes_old_base_and_range_packs_and_preserves_every_kept_point() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let disk = RamDisk::new();
    let mut dst = archive(&disk);
    let packs = || {
        RamMedia::new(&disk)
            .list("")
            .unwrap()
            .into_iter()
            .filter(|path| path.ends_with("-chunks"))
            .collect::<BTreeSet<_>>()
    };
    let put = |bytes: &'static [u8]| {
        let id = home.store().blobs().put(bytes).unwrap();
        home.act(MAIN, |tx| tx.put_record(principal(3), vec![reference(id)]))
            .unwrap();
        (id, bytes)
    };
    let a = put(b"a");
    let p = plan(1 << 20);
    let base = home.start_archive(&mut dst, p, [3; 32]).unwrap();
    home.store().activate_archive(&base).unwrap();
    let b = put(b"b");
    let c = put(b"c");
    home.archive_step(&mut dst, 16).unwrap();
    let old_packs = packs();
    assert_eq!(old_packs.len(), 2);
    let (old, next) = home
        .rotate_archive(
            &mut dst,
            BackupRequest {
                attempt: [6; 32],
                ..p.request
            },
            [3; 32],
        )
        .unwrap();
    check_points(&dst, old, &[a, b, c]);
    put(b"a");
    put(b"c");
    let tip = home
        .archive_step(&mut dst, 16)
        .unwrap()
        .acknowledged
        .unwrap();
    let limits = p.request.limits;
    let chain = dst.verify_chain(tip, limits).unwrap();
    let witness = chain
        .anchor_request(
            None,
            next.cut.through,
            AuditSigner {
                key_id: [8; 32],
                policy_epoch: 1,
            },
            None,
        )
        .unwrap();
    home.store()
        .confirm_witness(&witness, witness.id())
        .unwrap();
    drop(chain);
    check_points(&dst, tip, &[c, a, c]);
    let report = dst.prune(home.store(), old, limits, None).unwrap();
    dst.prune(home.store(), old, limits, Some(report)).unwrap();
    assert!(packs().is_disjoint(&old_packs));
    check_points(&dst, tip, &[c, a, c]);
}
