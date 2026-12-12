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
    let base = base.into_bytes();
    let id = source.store().blobs().put(b"x").unwrap();
    source
        .act(MAIN, |tx| tx.put_record(principal(4), vec![reference(id)]))
        .unwrap();
    let delta = source
        .replica_transfer(binding(), DEPLOYMENT, Some(cut))
        .unwrap()
        .unwrap();
    let end = delta.point();
    let bytes = delta.into_bytes();
    let mut recovered_synced = false;
    let mut retried = false;
    for (nth, effect) in (1..=8)
        .flat_map(|n| [FaultEffect::CrashBefore, FaultEffect::CrashAfter].map(|effect| (n, effect)))
    {
        let disk = RamDisk::new();
        drop(follower(&disk, FaultPlan::none()));
        no_writer(&disk);
        let r = follower(&disk, FaultPlan::none());
        r.receive(&base, [0; 32]).unwrap();
        r.apply().unwrap();
        let incarnation = r.status().unwrap().incarnation;
        drop(r);
        let r = follower(
            &disk,
            FaultPlan::crash_at(MediaOp::AtomicReplace, nth, effect),
        );
        if r.receive(&bytes, [1; 32]).is_ok() {
            break;
        }
        assert_eq!(disk.crashes(), 1);

        drop(r);
        no_writer(&disk);
        let r = follower(&disk, FaultPlan::none());
        let status = r.status().unwrap();
        if status.applied == Some(end) {
            recovered_synced = true;
        } else {
            assert_eq!(status.applied, Some(cut));
            retried = true;
        }
        assert_eq!(status.incarnation, incarnation);
        assert_eq!(r.receive(&bytes, [1; 32]).unwrap(), end);
        r.apply().unwrap();
        assert_eq!(r.status().unwrap().applied, Some(end));
        drop(r);
        disk.crash();
        assert_eq!(
            follower(&disk, FaultPlan::none()).status().unwrap().applied,
            Some(end)
        );
    }
    assert!(retried && recovered_synced);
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
    let point = r.receive(&base.into_bytes(), [0; 32]).unwrap();
    r.apply().unwrap();
    let key = [7; 32];
    let client = r.challenge(&key).unwrap();
    let server = [1; 32];
    r.connected(client, server).unwrap();
    let connection = Replica::connection(binding().channel, client, server);
    let view = source.view(MAIN, Reader::new(who), None).unwrap();
    let body = ReplicaGrant::encode(&view, point, connection, 1, row, 3_000_000).unwrap();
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
    let end = r.receive(&next.into_bytes(), [1; 32]).unwrap();
    r.apply().unwrap();
    assert_eq!(r.status().unwrap().applied, Some(end));
    let (_, fields) = grant.fields(&[LABEL]).unwrap().unwrap();
    assert!(
        matches!(&fields[..],[DisclosedOptional::Present(cell)] if cell.as_ref()==[reference(old)])
    );
}
