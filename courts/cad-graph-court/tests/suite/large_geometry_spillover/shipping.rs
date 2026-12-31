//! What a CAD home ships of its derived solids: a backup inspected offline
//! and restored apart, a continuous archive whose chain verifies and
//! restores its tip, and a replica fed a base and tail past 45 MiB in
//! parts. Every copy the public surface can read holds the solids bit for
//! bit. A follower is read only through an authorized replica read, which
//! serves a row's declared fields and never a producer's output, and its
//! disk opens as nothing but a follower; so after each sync the follower
//! itself answers both features at the synced revision, the revision whose
//! commit carried both solids, which it could not apply without them.

use std::time::Duration;
use worth_query_decl::{Ability, EntityId, EntityRef, Rights};
use worth_query_host::{
    CommitId, Grant, GrantTarget, Home, HomeId, PinnedSnapshot, SnapshotRead, MAIN,
};
use worth_query_open::{
    RamDisk, RamMedia, ReadReplica, RecoveryLimits, RecoveryOptions, ReplicaSite,
};
use worth_query_ops::{
    ArchivePlan, BackupArchive, BackupId, BackupRequest, OpsHome, OpsSessionExt, RangeReceipt,
};

use super::program::{
    config, config_of, open, principal, scratch, solvers, sweep_solid, wrap_cut_solid, Operations,
    Parts, SweepFeature, SweepSolver, WrapCutFeature, WrapCutSolver, ENGINEER, HOME, MIB, SWEEP,
    WRAP_CUT,
};

const RESTORED: HomeId = HomeId::from_bytes([0xCC; 16]);
const DEPLOYMENT: [u8; 32] = [0xD2; 32];

/// The parts every copy must hold: a sweep and a wrap cut, both at
/// `revision`.
struct Solids {
    sweep: EntityRef<SweepFeature>,
    cut: EntityRef<WrapCutFeature>,
    revision: u32,
}

impl Solids {
    fn draw(home: &Home<Parts>, who: EntityId) -> Self {
        let session = home.session(who).unwrap();
        Self {
            sweep: super::program::run_action(
                &session,
                super::program::InsertSweep {
                    name: super::program::text("sweep_3"),
                },
            )
            .unwrap(),
            cut: super::program::run_action(
                &session,
                super::program::InsertWrapCut {
                    name: super::program::feature_name("wrap_cut_34"),
                    slots: 34,
                },
            )
            .unwrap(),
            revision: 0,
        }
    }

    fn revise(&mut self, home: &Home<Parts>, who: EntityId) {
        self.revision += 1;
        let session = home.session(who).unwrap();
        let (part, cut, revision) = (self.sweep, self.cut, self.revision);
        super::program::run_action(
            &session,
            super::program::ReviseBoth {
                sweep: part,
                cut,
                revision,
            },
        )
        .unwrap();
    }

    /// Asserts `pin` holds both solids bit for bit.
    fn held_by(&self, pin: &PinnedSnapshot<Parts>) {
        let swept = pin.output::<SweepSolver>(self.sweep).unwrap().unwrap();
        assert_eq!(swept.shell_bytes.as_bytes().len(), SWEEP);
        assert_eq!(swept, sweep_solid(3, self.revision));
        let cut = pin.output::<WrapCutSolver>(self.cut).unwrap().unwrap();
        assert_eq!(cut.shell_bytes.as_bytes().len(), WRAP_CUT);
        assert_eq!(cut, wrap_cut_solid(34, self.revision));
    }
}

fn head(home: &Home<Parts>, who: EntityId) -> CommitId {
    home.session(who).unwrap().pin().unwrap().commit()
}

/// Ships every range the archive lacks; answers its last tip.
fn ship(home: &Home<Parts>, archive: &mut BackupArchive) -> Option<RangeReceipt> {
    let mut shipped: Option<RangeReceipt> = None;
    loop {
        let status = worth_query_ops::OpsHome::new(home)
            .archive_step(archive, 64)
            .unwrap();
        let through = status.acknowledged.map(|tip| tip.through());
        if through == shipped.map(|tip| tip.through()) {
            return shipped;
        }
        shipped = status.acknowledged;
    }
}

fn plan() -> ArchivePlan {
    ArchivePlan {
        archive_id: [0xA3; 32],
        request: BackupRequest {
            attempt: [0xA4; 32],
            deployment: DEPLOYMENT,
            limits: RecoveryLimits::default(),
        },
        hold_bytes_cap: 1 << 28,
        max_frames_per_range: 64,
    }
}

#[test]
fn a_backup_inspected_offline_restores_both_solids_apart() {
    let dir = scratch("large-geometry-backup");
    let source = RamDisk::new();
    let home = open(RamMedia::new(&source));
    let who = principal(&home, "engineer", ENGINEER);
    let solids = Solids::draw(&home, who);
    let limits = RecoveryLimits::default();
    let request = BackupRequest {
        attempt: [0xB1; 32],
        deployment: DEPLOYMENT,
        limits,
    };
    let mut archive = BackupArchive::create(&dir).unwrap();
    let receipt = worth_query_ops::OpsHome::new(&home)
        .backup(&mut archive, request)
        .unwrap();
    assert_eq!(receipt.cut.main, head(&home, who));
    drop(home);
    drop(archive);

    let archive = BackupArchive::open(&dir).unwrap();
    let verified = archive
        .verify(BackupId::from_bytes(receipt.id.to_bytes()), limits)
        .unwrap();
    // The release the backup was cut under: the source home's.
    let source = solvers(worth_query_open::HomeBuilder::<Parts>::new(
        RamMedia::new(&source),
        config(),
    ));
    let release = source.installed_release(DEPLOYMENT).unwrap();
    let report = verified.inspect(&release, limits).unwrap();
    assert_eq!(report.cut, receipt.cut);
    let restored = RamMedia::new(&RamDisk::new());
    let (child, _) = solvers(worth_query_open::HomeBuilder::<Parts>::new(
        restored,
        config_of(RESTORED),
    ))
    .recovery_source(RecoveryOptions::new(HOME, DEPLOYMENT))
    .restore_isolated(verified)
    .unwrap();
    let pinned = child.inspect(who).unwrap();
    assert_eq!(pinned.commit(), receipt.cut.main);
    solids.held_by(&pinned);
    drop((pinned, child));
    drop(archive);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A follower with nothing yet, which takes a base first.
fn follower(site: &ReplicaSite) -> ReadReplica<Parts> {
    solvers(worth_query_open::HomeBuilder::<Parts>::new(
        RamMedia::new(&RamDisk::new()),
        config(),
    ))
    .open_replica(site.clone())
    .unwrap()
}

/// Reads both features as `who` through `replica` over a route `peer`
/// holds: each request is answered by the follower, never the source.
fn read_through(
    home: &Home<Parts>,
    (site, peer, who): (&ReplicaSite, EntityId, EntityId),
    replica: &ReadReplica<Parts>,
    solids: &Solids,
) {
    let source = worth_query_ops::OpsHome::new(home)
        .replica_source(site.clone())
        .unwrap();
    let released = source.released_rows();
    let (client, server) = (replica.challenge().unwrap(), site.challenge().unwrap());
    let connection = ReplicaSite::connection(source.channel(), client, server);
    replica.connected(client, server).unwrap();
    let (wake, wait) = std::sync::mpsc::channel();
    let route = source
        .connect(peer, connection, move || wake.send(()).unwrap_or_default())
        .unwrap();
    route
        .acknowledge(&source, &replica.resume().unwrap(), None)
        .unwrap();
    let session = home.session(who).unwrap();
    let answer = || {
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        let request = route.take_request().unwrap().unwrap();
        route.answer(&replica.respond(&request).unwrap()).unwrap();
    };
    std::thread::scope(|scope| {
        let read = scope.spawn(|| session.replicated_row(solids.sweep));
        answer();
        assert_eq!(read.join().unwrap().unwrap().revision, solids.revision);
        let read = scope.spawn(|| session.replicated_row(solids.cut));
        answer();
        assert_eq!(read.join().unwrap().unwrap().revision, solids.revision);
    });
    assert_eq!(
        source.released_rows(),
        released + 2,
        "the follower answered"
    );
}

/// Feeds `replica` every part the source holds for it; answers the
/// transfers sent and their bytes.
fn replicate(
    home: &Home<Parts>,
    (site, peer): (&ReplicaSite, EntityId),
    replica: &ReadReplica<Parts>,
    archive: &mut BackupArchive,
) -> (usize, usize) {
    let (mut parts, mut bytes) = (0, 0);
    loop {
        let source = worth_query_ops::OpsHome::new(home)
            .replica_source(site.clone())
            .unwrap();
        let packet = match source.next(peer, &replica.resume().unwrap()) {
            Ok(Some((_, packet))) => packet,
            Ok(None) => return (parts, bytes),
            // A base cuts a checkpoint, which waits for the archive.
            Err(error) if error.code() == "STORE_ARCHIVE_BEHIND" => {
                ship(home, archive);
                continue;
            }
            Err(error) => panic!("{error:?}"),
        };
        assert!(packet.len() <= ReadReplica::<Parts>::MAX_TRANSFER);
        (parts, bytes) = (parts + 1, bytes + packet.len());
        if replica.receive(&packet).unwrap().is_some() {
            replica.apply().unwrap();
        }
    }
}

#[test]
fn an_archive_and_a_replica_carry_a_base_and_a_tail_of_solids_in_parts() {
    let dir = scratch("large-geometry-archive");
    let home = open(RamMedia::new(&RamDisk::new()));
    let who = principal(&home, "engineer", ENGINEER);
    let peer = home.govern(|tx| tx.set_principal(b"peer", true)).unwrap().0;
    let ability = Operations::Replicate.ability();
    let site =
        ReplicaSite::new([3; 32], [4; 32], 1, ability, [5; 32], (b"source", b"peer")).unwrap();
    for (label, rights, target) in [
        (
            "peer@main",
            Rights::of(&[Ability::Enter]),
            GrantTarget::Branch(MAIN),
        ),
        ("peer@replica", Rights::of(&[ability]), site.target(HOME)),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        home.govern(|tx| tx.grant(&Grant::allow(id, peer, rights, target)))
            .unwrap();
    }
    let mut archive = BackupArchive::create(&dir).unwrap();
    let base = OpsHome::new(&home)
        .start_archive(&mut archive, plan())
        .unwrap();
    OpsHome::new(&home).activate_archive(&base).unwrap();

    let mut solids = Solids::draw(&home, who);
    let replica = follower(&site);
    let (parts, sent) = replicate(&home, (&site, peer), &replica, &mut archive);
    assert!(parts > 1, "the base reaches the follower in parts");
    assert_eq!(replica.status().unwrap().main_head, Some(head(&home, who)));
    read_through(&home, (&site, peer, who), &replica, &solids);
    // The tail: both parts revised in one commit, past one transfer.
    solids.revise(&home, who);
    let (more, tail) = replicate(&home, (&site, peer), &replica, &mut archive);
    assert!(more > 1, "the tail reaches the follower in parts");
    println!("replica base: {parts} transfers, {sent} B; tail: {more} transfers, {tail} B");
    assert!(sent > 45 * MIB && tail > 45 * MIB, "{sent} + {tail}");
    assert_eq!(replica.status().unwrap().main_head, Some(head(&home, who)));
    read_through(&home, (&site, peer, who), &replica, &solids);

    let tip = ship(&home, &mut archive).expect("the archive holds the tip");
    let limits = RecoveryLimits::default();
    let coverage = archive.coverage(tip, limits).unwrap();
    let prefix = coverage
        .select(coverage.at_lsn(tip.through()).unwrap())
        .unwrap();
    let (child, _) = solvers(worth_query_open::HomeBuilder::<Parts>::new(
        RamMedia::new(&RamDisk::new()),
        config_of(RESTORED),
    ))
    .recovery_source(RecoveryOptions::new(HOME, DEPLOYMENT))
    .restore_through(prefix)
    .unwrap();
    let pinned = child.inspect(who).unwrap();
    assert_eq!(
        pinned.commit(),
        head(&home, who),
        "the archive restores its tip"
    );
    solids.held_by(&pinned);
    drop((pinned, child));
    drop(coverage);
    drop(archive);
    let _ = std::fs::remove_dir_all(&dir);
}
