//! Exercise the actual object/WAL/manifest crash boundaries and writer doors.
use super::*;
use worth_home::{recovery_lineage, Replica};
use worth_id::HomeId;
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
    let (mut cursor, base) = source.replica_base(binding(), DEPLOYMENT).unwrap();
    let cut = base.point();
    let base = base.into_bytes();
    let id = source.blobs().put(b"x").unwrap();
    source
        .act(MAIN, |tx| tx.put_record(principal(4), vec![reference(id)]))
        .unwrap();
    cursor.resume(cut).unwrap();
    let offer = source.replica_extension(&mut cursor).unwrap().unwrap();
    assert!(!offer.completes());
    let probe = follower(&RamDisk::new(), FaultPlan::none());
    probe.receive(&base, [0; 32]).unwrap();
    probe.apply().unwrap();
    probe.receive(&offer.into_bytes(), [0; 32]).unwrap();
    cursor
        .resume_with(&probe.resume().unwrap().unwrap())
        .unwrap();
    let delta = source.replica_extension(&mut cursor).unwrap().unwrap();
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
        assert_eq!(r.receive(&bytes, [1; 32]).unwrap(), Some(end));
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
    use worth_home::ReplicaGrant;
    use worth_id::{derive, Domain};
    use worth_relational::Reader;
    let source = open(&RamDisk::new(), schema(), &clock());
    let who = principal(1);
    admit(&source, who, SCOPE, &[Ability::Read]);
    let old = source.blobs().put(b"a").unwrap();
    let (row, _) = insert_blob(&source, MAIN, old);
    let r = follower(&RamDisk::new(), FaultPlan::none());
    let (mut cursor, base) = source.replica_base(binding(), DEPLOYMENT).unwrap();
    let point = r.receive(&base.into_bytes(), [0; 32]).unwrap().unwrap();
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
    cursor.resume(point).unwrap();
    let next = source.replica_extension(&mut cursor).unwrap().unwrap();
    let end = r.receive(&next.into_bytes(), [1; 32]).unwrap().unwrap();
    r.apply().unwrap();
    assert_eq!(r.status().unwrap().applied, Some(end));
    let (_, fields) = grant.fields(&[LABEL]).unwrap().unwrap();
    assert!(
        matches!(&fields[..],[DisclosedOptional::Present(cell)] if cell.as_ref()==[reference(old)])
    );
}

#[test]
fn replica_reclaimed_branch_blob_ends_coverage_even_with_readable_wal() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::WalRead, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let (mut cursor, base) = home.replica_base(binding(), DEPLOYMENT).unwrap();
    let disk = RamDisk::new();
    let r = follower(&disk, FaultPlan::none());
    let cut = r.receive(&base.into_bytes(), [0; 32]).unwrap().unwrap();
    r.apply().unwrap();
    drop(r);

    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let id = home.blobs().put(b"temporary attachment").unwrap();
    insert_blob(&home, branch, id);
    home.delete_branch(branch, None, worth_home::DeleteNote::None)
        .unwrap();
    // A concurrent WAL reader keeps the segment, without pinning objects.
    cursor.resume(cut).unwrap();
    let other = home.clone();
    let mut retry = cursor.clone();
    gate.arm();
    let read = spawn(move || other.replica_extension(&mut retry));
    gate.await_parked();
    assert_eq!(sweep(&home), 1);
    gate.release();
    let retained = read.finish("original fork frame").unwrap().unwrap();

    let r = follower(&disk, FaultPlan::none());
    let resume = r.resume().unwrap().unwrap().point;
    assert_eq!(resume, cut);
    cursor.resume(resume).unwrap();
    let fork = home.replica_extension(&mut cursor).unwrap().unwrap();
    assert_eq!(retained.point(), fork.point());
    let before = r.receive(&fork.into_bytes(), [1; 32]).unwrap().unwrap();
    r.apply().unwrap();
    cursor.resume(before).unwrap();
    assert!(matches!(
        home.replica_extension(&mut cursor),
        Err(Error::Store(worth_store::Error::OutsideCoverage))
    ));
    assert_eq!(r.status().unwrap().applied, Some(before));
}

#[test]
fn replica_pruned_tag_target_only_ends_coverage_when_checkpointed() {
    // Two equal-length tag records at the same position. Substitute
    // the donor frame on media without giving a live Home a second writer.
    use worth_store::Media;
    let setup = |disk: &RamDisk, content: &[u8]| {
        let gate = Arc::new(Gate::default());
        let media = GatedMedia::new(disk, Gated::WalRead, &gate);
        let home = Home::open_shared(media, schema(), config(&clock()))
            .unwrap()
            .0;
        let (_, target) = insert_blob(&home, MAIN, home.blobs().put(content).unwrap());
        let (mut cursor, base) = home.replica_base(binding(), DEPLOYMENT).unwrap();
        cursor.resume(base.point()).unwrap();
        home.tag_frontier_expected(principal(7), None, target)
            .unwrap();
        (home, target, cursor, gate)
    };
    let donor = RamDisk::new();
    let (_, target, _, _) = setup(&donor, b"x");
    let disk = RamDisk::new();
    let (home, own, mut cursor, gate) = setup(&disk, b"y");
    assert_ne!(own, target);
    let name = format!(
        "wal/{}",
        RamMedia::new(&disk).list("wal").unwrap().pop().unwrap()
    );
    let bytes = donor.contents(&name).unwrap();
    assert_eq!(bytes.len(), disk.contents(&name).unwrap().len());
    assert!(disk.corrupt(&name, 0, &bytes));
    assert!(
        matches!(home.replica_extension(&mut cursor), Err(Error::UnknownCommit(id)) if id == target)
    );
    let other = home.clone();
    gate.arm();
    let read = spawn(move || other.replica_extension(&mut cursor));
    gate.await_parked();
    home.checkpoint().unwrap();
    gate.release();
    assert!(matches!(
        read.finish("retained tag frame"),
        Err(Error::Store(worth_store::Error::OutsideCoverage))
    ));
}

#[test]
fn replica_grant_past_its_expiry_stays_refused_when_the_follower_clock_is_set_back() {
    use super::super::emergency_elevation::SetClock;
    use std::sync::atomic::AtomicI64;
    use worth_home::{HomeConfig, ReplicaGrant};
    use worth_id::{derive, Domain};
    use worth_relational::Reader;
    let source = open(&RamDisk::new(), schema(), &clock());
    let who = principal(1);
    admit(&source, who, SCOPE, &[Ability::Read]);
    let row = source.act(MAIN, |tx| {
        let row = tx.create(NODE, 0, SCOPE)?;
        tx.put(row, LABEL, vec![Value::Int(1)])?;
        Ok(row)
    });
    let row = row.unwrap().0;
    let time = Arc::new(SetClock(AtomicI64::new(1_000_000)));
    let r = Replica::open(
        StoreSource::Shared(Arc::new(RamMedia::new(&RamDisk::new()))),
        schema(),
        HomeConfig::new(HOME, time.clone()),
        DEPLOYMENT,
        binding(),
    )
    .unwrap();
    let (_, base) = source.replica_base(binding(), DEPLOYMENT).unwrap();
    let point = r.receive(&base.into_bytes(), [0; 32]).unwrap().unwrap();
    r.apply().unwrap();
    let key = [7; 32];
    let client = r.challenge(&key).unwrap();
    r.connected(client, [1; 32]).unwrap();
    let connection = Replica::connection(binding().channel, client, [1; 32]);
    let view = source.view(MAIN, Reader::new(who), None).unwrap();
    let request = |sequence| {
        let body = ReplicaGrant::encode(&view, point, connection, sequence, row, 3_000_000);
        let body = body.unwrap();
        let tag = derive(
            Domain::RecoveryRange,
            &[b"single read", &key, &binding().channel, &body],
        );
        r.admit(&key, &[tag.as_slice(), &body].concat()).map(drop)
    };
    request(1).unwrap();
    time.shift(5_000_000);
    assert!(request(2).is_err(), "expired");
    time.shift(-5_000_000);
    assert!(request(3).is_err(), "a clock set back never restores it");
}

mod reopen_retry;
