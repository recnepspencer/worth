use super::*;

#[test]
fn live_cost_is_independent_of_history_and_the_verified_base_closure() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let sink = Arc::new(RamMedia::new(&RamDisk::new()));
    let meter = sink.observer();
    let mut dst = BackupArchive::on_media(sink, DirectoryMode::CreateOnly).unwrap();
    let mut plan = plan(1 << 20);
    let defaults = RecoveryLimits::default();
    plan.request.limits.max_depth = defaults.max_depth + 8;
    plan.request.limits.max_bytes = 2 << 30;
    let published = store
        .prepare_archive(plan, cut().lineage, cut().release)
        .unwrap()
        .publish(&[])
        .unwrap();
    let mut parts = dst.begin(plan.request).unwrap();
    let mut top = parts.page(b"leaf", &[]).unwrap();
    for _ in 0..defaults.max_depth {
        top = parts.page(b"parent", &[top]).unwrap();
    }
    let id = store.blobs().put(&vec![55; 256 << 10]).unwrap();
    parts.blob(store.blobs().reader(id).unwrap()).unwrap();
    let base = parts
        .finish(
            &store.covered_range(0).unwrap(),
            BackupCut {
                generation: published.generation,
                epoch: store.epoch().get(),
                ..cut()
            },
            top,
        )
        .unwrap();
    assert!(matches!(
        dst.verify(base.id, defaults),
        Err(Error::TooLarge { .. })
    ));
    Store::activate_archive(store.archive_control(), &base).unwrap();
    let mut prior = None;
    let mut tip = None;
    for _ in 0..32 {
        append(&store, 1);
        tip = step(&mut dst, &store, 1).unwrap().acknowledged;
        let before = meter.snapshot();
        assert_eq!(step(&mut dst, &store, 1).unwrap().acknowledged, tip);
        let cost = meter.snapshot().since(&before);
        assert!(
            cost.read_bytes < 4096,
            "live check read a base object: {cost:?}"
        );
        let observed = (cost.reads, cost.read_bytes);
        assert_eq!(*prior.get_or_insert(observed), observed);
    }
    let chain = dst.verify_chain(tip.unwrap(), plan.request.limits).unwrap();
    assert_eq!(chain.records().len(), 32);
    assert_eq!(chain.base().blobs().get(&id), Some(&(256 << 10)));
}

#[test]
fn damaged_acknowledged_inventory_prevents_the_next_ack() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let sink = RamDisk::new();
    let mut dst = archive(&sink);
    let base = start(&store, &mut dst, 1 << 20);
    Store::activate_archive(store.archive_control(), &base).unwrap();
    append(&store, 3);
    step(&mut dst, &store, 1).unwrap();
    let media = RamMedia::new(&sink);
    let first = media.list("").unwrap();
    let prior = step(&mut dst, &store, 1).unwrap();
    let name = media
        .list("")
        .unwrap()
        .into_iter()
        .find(|n| n.ends_with("-range") && !first.contains(n))
        .unwrap();
    let mut bytes = sink.contents(&name).unwrap();
    // Inventory digest precedes three u64s and both interval digests.
    let inventory = bytes.len() - (32 + 3 * 8 + 2 * 32);
    bytes[inventory] ^= 1;
    assert!(sink.corrupt(&name, 0, &bytes));
    assert_eq!(step(&mut dst, &store, 1), Err(Error::ArchiveDiverged));
    assert_eq!(
        Store::archive_status(store.archive_control()).unwrap(),
        Some(prior)
    );
    assert!(dst
        .verify_chain(prior.acknowledged.unwrap(), RecoveryLimits::default())
        .is_err());
}
