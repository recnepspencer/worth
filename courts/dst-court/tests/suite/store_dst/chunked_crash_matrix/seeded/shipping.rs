//! What the seeded home ships: the log to a continuous archive, which each
//! checkpoint waits for, a base and tail to a replica, and the archived tip
//! restored apart.

use std::collections::BTreeSet;

use worth_query_host::{HomeId, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia, ReadReplica, RecoveryLimits, ReplicaSite};
use worth_query_ops::{ArchivePlan, BackupRequest, RangeReceipt, ReclaimLimits};

use super::super::world::{config, config_of, Crashes, HOME};
use super::{Archived, World};

const RESTORED: HomeId = HomeId::from_bytes([0xC9; 16]);
const DEPLOYMENT: [u8; 32] = [0xD1; 32];

impl World {
    /// Ships the log to the archive, which a checkpoint waits for, then
    /// checkpoints and reclaims everything nothing reads.
    /// The first checkpoint after a reopen logs the deferred incarnation
    /// past the archive's ack, so it ships that record and retries once.
    pub(super) fn sweep(&mut self) {
        self.archive_step();
        if let Err(error) = worth_query_ops::OpsHome::new(self.home()).checkpoint() {
            assert_eq!(error.code(), "STORE_ARCHIVE_BEHIND", "{error:?}");
            self.archive_step();
            worth_query_ops::OpsHome::new(self.home())
                .checkpoint()
                .expect("a checkpoint");
        }
        let home = self.home();
        worth_query_ops::OpsHome::new(home)
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)
            .expect("the sweep");
        self.stale = true;
        self.check();
    }

    /// Ships every range of the log the archive does not hold yet.
    pub(super) fn archive_step(&mut self) {
        let mut archive = self.archive.take().expect("the archive is attached");
        let storage = worth_query_ops::OpsHome::new(self.home());
        let mut shipped = None;
        loop {
            let status = storage
                .archive_step(&mut archive, 64)
                .expect("the archive steps");
            let through = status.acknowledged.map(|tip| tip.through());
            if through == shipped.map(|tip: RangeReceipt| tip.through()) {
                break;
            }
            shipped = status.acknowledged;
        }
        self.archive = Some(archive);
        if let Some(tip) = shipped {
            let (head, model) = (self.head(), self.model.clone());
            self.archived = Some(Archived { tip, head, model });
        }
    }

    /// Feeds the replica every part the source holds for it, then checks
    /// it follows the head. A base cuts a checkpoint, so it first ships
    /// what the archive lacks, as [`World::sweep`] does.
    /// A transfer past what one packet holds ships in parts, which carry
    /// wire tag 3 (base) or 4 (tail) after the token and the import tag.
    pub(super) fn replicate(&mut self) {
        let mut parted = BTreeSet::new();
        loop {
            let next = worth_query_ops::OpsHome::new(self.home())
                .replica_source(self.site.clone())
                .expect("the replica source opens")
                .next(
                    self.peer,
                    &self
                        .follower
                        .resume()
                        .expect("the follower reports its resume point"),
                );
            let bytes = match next {
                Ok(Some((point, bytes))) => {
                    if let Some(&tag @ (3 | 4)) = bytes.get(64) {
                        self.coverage.parts += 1;
                        parted.insert((point.epoch(), point.lsn(), tag));
                    }
                    bytes
                }
                Ok(None) => break,
                Err(ref e) if e.code() == "STORE_ARCHIVE_BEHIND" => {
                    self.archive_step();
                    continue;
                }
                Err(ref e) if self.stale && e.code() == "STORE_OUTSIDE_COVERAGE" => {
                    self.follower = follower(&self.site);
                    self.stale = false;
                    continue;
                }
                Err(error) => panic!("{error:?}"),
            };
            if self
                .follower
                .receive(&bytes)
                .expect("the follower receives a frame")
                .is_some()
            {
                self.follower.apply().expect("the follower applies");
            }
        }
        self.coverage.multipart += parted.len();
        self.stale = false;
        assert_eq!(
            self.follower
                .status()
                .expect("the follower reports status")
                .main_head,
            Some(self.head())
        );
    }

    /// The last archived tip, restored apart, holds what the home did then.
    pub(super) fn restore(&mut self) {
        let Some(Archived { tip, head, model }) = self.archived.take() else {
            return;
        };
        let archive = self.archive.take().expect("the archive is attached");
        let limits = RecoveryLimits::default();
        let coverage = archive
            .coverage(tip, limits)
            .expect("the archive covers the tip");
        let prefix = coverage
            .select(
                coverage
                    .at_lsn(tip.through())
                    .expect("the coverage reaches the tip"),
            )
            .expect("the recovery point selects");
        let (child, _) = worth_query_open::HomeBuilder::<Crashes>::new(
            RamMedia::new(&RamDisk::new()),
            config_of(RESTORED),
        )
        .recovery_source(worth_query_open::RecoveryOptions::new(HOME, DEPLOYMENT))
        .restore_through(prefix)
        .expect("the archive restores");
        let pinned = child
            .inspect(self.who)
            .expect("the restored child inspects");
        assert_eq!(pinned.commit(), head, "the archive restores its tip");
        for (id, row) in &model.solids {
            assert_eq!(&pinned.row(*id).expect("the row"), row);
        }
        assert!(model
            .plates
            .iter()
            .all(|(id, _)| pinned.exists(*id).expect("existence")));
        drop(pinned);
        drop(child);
        drop(coverage);
        drop(archive);
        std::fs::remove_dir_all(&self.dir).expect("the archive dir clears");
    }
}

pub(super) fn plan() -> ArchivePlan {
    ArchivePlan {
        archive_id: [0xA1; 32],
        request: BackupRequest {
            attempt: [0xA2; 32],
            deployment: DEPLOYMENT,
            limits: RecoveryLimits::default(),
        },
        hold_bytes_cap: 1 << 27,
        max_frames_per_range: 64,
    }
}

/// A follower with nothing yet, which takes a base first.
pub(super) fn follower(site: &ReplicaSite) -> ReadReplica<Crashes> {
    worth_query_open::HomeBuilder::<Crashes>::new(RamMedia::new(&RamDisk::new()), config())
        .open_replica(site.clone())
        .expect("the replica opens")
}
