//! Exercise the actual object/WAL/manifest crash boundaries and writer doors.
use super::*;
use worth_id::HomeId;
use worth_relational::{recovery_lineage, Replica};
use worth_store::{
    FaultEffect, FaultPlan, MediaOp, RamMedia, ReplicaBinding, Store, StoreConfig, StoreSource,
};

const HOME: HomeId = HomeId::from_bytes([9; 16]);
const DEPLOYMENT: [u8; 32] = [8; 32];

fn binding() -> ReplicaBinding {
    ReplicaBinding {
        lineage: recovery_lineage(HOME, DEPLOYMENT),
        release: [3; 32],
        member: [4; 32],
        generation: 1,
        channel: [6; 32],
        authority: Replica::authority(&[7; 32]),
    }
}

fn follower(disk: &RamDisk, plan: FaultPlan) -> Replica {
    Replica::open(
        StoreSource::Shared(Arc::new(RamMedia::with_faults(disk, plan))),
        schema(),
        config(&clock()),
        DEPLOYMENT,
        binding(),
    )
    .unwrap()
}

fn parts(mut transfer: worth_store::ReplicaTransfer) -> Vec<Vec<u8>> {
    let mut parts = Vec::new();
    loop {
        let (data, last) = transfer.part().unwrap();
        parts.push(data);
        if last {
            return parts;
        }
    }
}
fn deliver(
    r: &Replica,
    parts: &[Vec<u8>],
    token: [u8; 32],
) -> Result<worth_store::ReplicaPoint, Error> {
    let (last, body) = parts.split_last().unwrap();
    let mut stage = Default::default();
    for data in body {
        r.stage(&mut stage, data)?;
    }
    r.receive(stage, last, token)
}
fn no_writer(disk: &RamDisk) {
    assert!(matches!(
        Store::open(RamMedia::new(disk), StoreConfig::new(HOME)),
        Err(worth_store::Error::ReplicaRole)
    ));
    assert!(Home::open(RamMedia::new(disk), schema(), config(&clock())).is_err());
}

#[test]
fn replica_crashes_around_blob_and_wal_sync_never_lose_an_ack() {
    let source = open(&RamDisk::new(), schema(), &clock());
    admit(&source, principal(1), SCOPE, &[Ability::Read]);
    let base = source
        .replica_transfer(binding(), DEPLOYMENT, None)
        .unwrap()
        .unwrap();
    let cut = base.point();
    let base = parts(base);
    let id = source.store().blobs().put(b"x").unwrap();
    source
        .act(MAIN, |tx| tx.put_record(principal(4), vec![reference(id)]))
        .unwrap();
    let delta = source
        .replica_transfer(binding(), DEPLOYMENT, Some(cut))
        .unwrap()
        .unwrap();
    let end = delta.point();
    let bytes = parts(delta);
    let mut recovered_synced = false;
    let mut retried = false;
    let mut prepared = false;
    for (nth, effect) in (1..=8)
        .flat_map(|n| [FaultEffect::CrashBefore, FaultEffect::CrashAfter].map(|effect| (n, effect)))
    {
        let disk = RamDisk::new();
        drop(follower(&disk, FaultPlan::none()));
        no_writer(&disk);
        let r = follower(&disk, FaultPlan::none());
        deliver(&r, &base, [0; 32]).unwrap();
        r.apply().unwrap();
        let incarnation = r.status().unwrap().incarnation;
        drop(r);
        let r = follower(
            &disk,
            FaultPlan::crash_at(MediaOp::AtomicReplace, nth, effect),
        );
        if deliver(&r, &bytes, [1; 32]).is_ok() {
            break;
        }
        assert_eq!(disk.crashes(), 1);

        drop(r);
        no_writer(&disk);
        let r = follower(&disk, FaultPlan::none());
        let status = r.status().unwrap();
        let complete = effect == FaultEffect::CrashBefore
            && disk
                .contents("wal/0000000000000001.wal")
                .is_some_and(|bytes| bytes.len() > 40);
        if complete {
            prepared = true;
            assert_eq!(status.received, Some(end));
            assert_eq!(status.durable, Some(cut));
            assert_eq!(status.applied, Some(cut));
            assert_eq!(r.resume().unwrap().unwrap().0, cut);
        }
        if status.applied == Some(end) {
            recovered_synced = true;
        } else {
            assert_eq!(status.applied, Some(cut));
            retried = true;
        }
        assert_eq!(status.incarnation, incarnation);
        let retry = source
            .replica_transfer(binding(), DEPLOYMENT, Some(r.resume().unwrap().unwrap().0))
            .unwrap();
        if let Some(transfer) = retry {
            assert_eq!(deliver(&r, &parts(transfer), [1; 32]).unwrap(), end);
            r.apply().unwrap();
        }
        let after = r.status().unwrap();
        assert_eq!(after.applied, Some(end));
        if complete {
            prepared_trace(cut, incarnation.unwrap(), status, after);
        }
        drop(r);
        disk.crash();
        assert_eq!(
            follower(&disk, FaultPlan::none()).status().unwrap().applied,
            Some(end)
        );
    }
    assert!(prepared && retried && recovered_synced);
}

fn prepared_trace(
    cut: worth_store::ReplicaPoint,
    incarnation: u64,
    status: worth_relational::ReplicaStatus,
    after: worth_relational::ReplicaStatus,
) {
    let sample = |op: &str, state: worth_relational::ReplicaStatus| {
        let ack = state.durable.unwrap().lsn() - cut.lsn();
        let applied = state.applied.unwrap().lsn() - cut.lsn();
        let local = state.incarnation.unwrap() - incarnation;
        format!(r#"    {{ "op": "{op}", "ack": {ack}, "applied": {applied}, "local": {local} }}"#)
    };
    let observed = format!(
        "{{\n  \"vars\": [\"s\"],\n  \"states\": [\n    {{}},\n{},\n{}\n  ]\n}}\n",
        sample("prepared", status),
        sample("retry", after)
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../proofs/quint/store/prepared.itf.json"
            ),
            observed,
        )
        .unwrap();
    } else {
        assert_eq!(
            observed,
            include_str!("../../../../../proofs/quint/store/prepared.itf.json")
        );
    }
}

#[test]
fn replica_grant_keeps_one_old_row_coherent_during_apply() {
    use worth_id::{derive, Domain};
    use worth_relational::{Reader, ReplicaGrant};
    let source = open(&RamDisk::new(), schema(), &clock());
    let who = principal(1);
    admit(&source, who, SCOPE, &[Ability::Read]);
    let old = source.store().blobs().put(b"a").unwrap();
    let (row, _) = insert_blob(&source, MAIN, old);
    let r = follower(&RamDisk::new(), FaultPlan::none());
    let base = source
        .replica_transfer(binding(), DEPLOYMENT, None)
        .unwrap()
        .unwrap();
    let point = deliver(&r, &parts(base), [0; 32]).unwrap();
    r.apply().unwrap();
    let key = [7; 32];
    let client = r.challenge(&key).unwrap();
    let server = [1; 32];
    r.connected(client, server).unwrap();
    let connection = Replica::connection(binding().channel, client, server);
    let view = source.view(MAIN, Reader::new(who), None).unwrap();
    let body = ReplicaGrant::encode(
        &view,
        source.store().match_replica(point).unwrap(),
        connection,
        1,
        row,
        3_000_000,
    )
    .unwrap();
    let tag = derive(
        Domain::RecoveryRange,
        &[b"single read", &key, &binding().channel, &body],
    );
    let grant = r.admit(&key, &[tag.as_slice(), &body].concat()).unwrap();
    source
        .act(MAIN, |tx| tx.put(row, LABEL, vec![Value::Int(3)]))
        .unwrap();
    let next = source
        .replica_transfer(binding(), DEPLOYMENT, Some(point))
        .unwrap()
        .unwrap();
    let end = deliver(&r, &parts(next), [1; 32]).unwrap();
    r.apply().unwrap();
    assert_eq!(r.status().unwrap().applied, Some(end));
    let (_, fields) = grant.fields(&[LABEL]).unwrap().unwrap();
    assert!(
        matches!(&fields[..],[DisclosedOptional::Present(cell)] if cell.as_ref()==[reference(old)])
    );
}

#[test]
fn replica_reclaimed_branch_blob_ends_coverage_even_with_readable_wal() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let store = home.store();
    let send = |after| home.replica_transfer(binding(), DEPLOYMENT, after);
    let disk = RamDisk::new();
    let r = follower(&disk, FaultPlan::none());
    let base = send(None).unwrap().unwrap();
    let cut = deliver(&r, &parts(base), [0; 32]).unwrap();
    r.apply().unwrap();
    drop(r);

    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let id = store.blobs().put(b"temporary attachment").unwrap();
    insert_blob(&home, branch, id);
    home.delete_branch::<Error>(branch, None, |_| Ok(()))
        .unwrap();
    // A concurrent WAL reader keeps the segment, without pinning objects.
    let loan = store
        .read_durable_range(cut.lsn(), store.durable_lsn())
        .unwrap();
    assert_eq!(sweep(&home), 1);
    drop(loan);

    let r = follower(&disk, FaultPlan::none());
    let (resume, _) = r.resume().unwrap().unwrap();
    assert_eq!(resume, cut);
    // The missing object anywhere in the batch ends coverage before
    // even its leading fork becomes visible.
    let before = resume;
    assert!(matches!(
        send(Some(before)),
        Err(Error::Store(worth_store::Error::OutsideCoverage))
    ));
    assert_eq!(r.status().unwrap().applied, Some(before));
}

#[test]
fn replica_pruned_tag_target_only_ends_coverage_when_checkpointed() {
    // Use a genuine tag delta with a target absent from the shipping graph.
    // The same lookup failure in live history must remain a hard error.
    let donor = open(&RamDisk::new(), schema(), &clock());
    let (_, target) = insert_blob(&donor, MAIN, donor.store().blobs().put(b"x").unwrap());
    let start = donor.store().durable_lsn();
    donor
        .tag_frontier_expected(principal(7), None, target)
        .unwrap();
    let tag = donor
        .store()
        .read_durable_range(start, start + 1)
        .unwrap()
        .records()
        .unwrap()
        .pop()
        .unwrap();

    let home = open(&RamDisk::new(), schema(), &clock());
    let store = home.store();
    let cut = home
        .replica_transfer(binding(), DEPLOYMENT, None)
        .unwrap()
        .unwrap()
        .point();
    let _receipt = store
        .commit(tag.payload(), worth_store::Durability::StrictFullSync, ())
        .unwrap();
    let send = || home.replica_transfer(binding(), DEPLOYMENT, Some(cut));
    assert!(matches!(send(), Err(Error::UnknownCommit(id)) if id == target));
    let loan = store
        .read_durable_range(cut.lsn(), store.durable_lsn())
        .unwrap();
    home.checkpoint().unwrap();
    assert_eq!(loan.records().unwrap().len(), 1);
    assert!(matches!(
        send(),
        Err(Error::Store(worth_store::Error::OutsideCoverage))
    ));
}
