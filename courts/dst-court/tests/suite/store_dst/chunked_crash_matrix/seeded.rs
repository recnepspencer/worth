//! Seeded runs of one home that interleave chunked commits, shells kept
//! outside their rows, power loss (between steps and inside a seeded media
//! operation of a process, its open included), deletion and reclamation, a
//! continuous archive and a replica fed in parts. The oracle is a model of
//! every acknowledged row: each reopen holds exactly it, a commit a crash
//! cut short lands whole or not at all, the replica follows the head, and
//! the archive restores what the home held when it was last stepped.
//! Each run reports what it met, counted from the media and the wire.

mod coverage;
mod oracle;
mod shipping;

use std::collections::BTreeSet;
use std::path::PathBuf;

use dst_court::{Rng, Trace};
use worth_query_decl::{Ability, BoundedString, EntityId, EntityRef, Rights};
use worth_query_host::{CommitId, Grant, GrantTarget, Home, MAIN};
use worth_query_open::{RamDisk, RamMedia, ReadReplica, ReplicaSite};
use worth_query_ops::{BackupArchive, RangeReceipt};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::world::{
    config, edit, engineer, open, Crashes, DeleteSolid, InsertPlates, InsertSolids, Operations,
    Plate, ReshellSolid, Solid, HOME, IN_PLACE, MIB,
};
pub use coverage::{sweep_seeds, Coverage};
use shipping::{follower, plan};

/// Media operations every open of the home makes, the lock and the
/// manifest, log, page and blob reads; none of them writes.
const OPEN_OPS: u64 = 14;

/// The home's acknowledged rows.
#[derive(Clone, Default)]
pub struct Model {
    pub plates: Vec<(EntityRef<Plate>, Plate)>,
    pub solids: Vec<(EntityRef<Solid>, Solid)>,
    pub deleted: Vec<EntityRef<Solid>>,
}

/// What the archive acknowledged last, and the home it covers.
struct Archived {
    tip: RangeReceipt,
    head: CommitId,
    model: Model,
}

pub struct World {
    rng: Rng,
    disk: RamDisk,
    home: Option<Home<Crashes>>,
    who: EntityId,
    peer: EntityId,
    site: ReplicaSite,
    follower: ReadReplica<Crashes>,
    /// The source restarted (its cursor is gone) or reclaimed history the
    /// follower's tail named since the last sync: an old point then
    /// retires the follower for a fresh base, never anything else.
    stale: bool,
    archive: Option<BackupArchive>,
    dir: PathBuf,
    archived: Option<Archived>,
    model: Model,
    /// Chunked commits still to land.
    chunked: usize,
    /// The least size of a chunked commit, in bytes.
    floor: usize,
    /// The `Begin` frames earlier chunked commits left on the log.
    begins: BTreeSet<(u32, u64)>,
    coverage: Coverage,
}

/// One commit's rows, written whole by one action.
#[derive(Clone)]
enum Write {
    Plates {
        start: u32,
        count: u32,
        len: u32,
    },
    Chunked {
        start: u32,
        count: u32,
        len: u32,
    },
    Solids {
        name: &'static str,
        len: u32,
        count: u8,
        first_seed: u8,
    },
    Reshell {
        at: usize,
        len: u32,
        seed: u8,
    },
    Delete(usize),
}

impl World {
    /// A home meeting `chunked` commits of `floor` to `floor + 3 MiB`.
    pub fn new(seed: u64, chunked: usize, floor: usize) -> Self {
        let disk = RamDisk::new();
        let home = open(RamMedia::new(&disk));
        let who = engineer(&home);
        let peer = home
            .govern(|tx| tx.set_principal(b"peer", true))
            .map(|(answer, _)| answer)
            .expect("a principal");
        let ability = Operations::Replicate.ability();
        let site = ReplicaSite::new([3; 32], [4; 32], 1, ability, [5; 32], (b"source", b"peer"))
            .expect("the replica site is well formed");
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
                .map(|_| ())
                .expect("the grant");
        }
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("chunked-home-{seed:x}"));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).expect("the stale scratch dir clears");
        }
        std::fs::create_dir_all(&dir).expect("the scratch dir is created");
        let mut archive = BackupArchive::create(&dir).expect("the archive is created");
        let storage = worth_query_ops::OpsHome::new(&home);
        let base = storage
            .start_archive(&mut archive, plan())
            .expect("the archive starts");
        storage
            .activate_archive(&base)
            .expect("the archive activates");
        let follower = follower(&site);
        Self {
            rng: Rng::new(seed),
            disk,
            home: Some(home),
            who,
            peer,
            site,
            follower,
            stale: false,
            archive: Some(archive),
            dir,
            archived: None,
            model: Model::default(),
            chunked,
            floor,
            begins: BTreeSet::new(),
            coverage: Coverage::default(),
        }
    }

    fn home(&self) -> &Home<Crashes> {
        self.home.as_ref().expect("a process runs")
    }

    fn head(&self) -> CommitId {
        self.home()
            .session(self.who)
            .expect("a session")
            .pin()
            .expect("a pin")
            .commit()
    }

    /// One of the run's chunked commits: in-place plates adding up to one
    /// WAL record past the 16 MiB frame payload.
    fn chunked(&mut self) -> Write {
        let bytes = self.floor + self.rng.index(3 * MIB);
        Write::Chunked {
            start: self.model.plates.len() as u32,
            count: (bytes / IN_PLACE) as u32,
            len: IN_PLACE as u32,
        }
    }

    /// A drawn commit: small rows mostly, a long shell often, and one of
    /// the run's chunked commits now and then; the rest close the run.
    fn draw(&mut self) -> Write {
        let solids = self.model.solids.len();
        if self.chunked > 0 && self.rng.chance(1, 4) {
            return self.chunked();
        }
        let shell = 16 * 1024 + self.rng.index(300 * 1024);
        let fill = self.rng.below(256) as u8;
        match self.rng.weighted(&[4, 3, 2, 2]) {
            1 => Write::Solids {
                name: "solid",
                len: shell as u32,
                count: 1,
                first_seed: fill,
            },
            2 if solids > 0 => Write::Reshell {
                at: self.rng.index(solids),
                len: shell as u32,
                seed: fill,
            },
            3 if solids > 0 => Write::Delete(self.rng.index(solids)),
            _ => Write::Plates {
                start: self.model.plates.len() as u32,
                count: 1,
                len: (64 + self.rng.index(4000)) as u32,
            },
        }
    }

    /// Writes `write` on the running process. Returns what it made, and
    /// whether the home acknowledged it.
    fn write(&mut self, write: &Write) -> (Model, bool) {
        let Ok(session) = self.home().session(self.who) else {
            return (self.model.clone(), false);
        };
        let mut after = self.model.clone();
        let done = match *write {
            Write::Plates { start, count, len } | Write::Chunked { start, count, len } => {
                match edit(&session, InsertPlates { start, count, len }) {
                    Ok(plates) => {
                        after.plates.extend(plates);
                        true
                    }
                    Err(_) => false,
                }
            }
            Write::Solids {
                name,
                len,
                count,
                first_seed,
            } => match edit(
                &session,
                InsertSolids {
                    name: BoundedString::new(name).expect("fits"),
                    len,
                    count,
                    first_seed,
                },
            ) {
                Ok(rows) => {
                    after.solids.extend(rows);
                    true
                }
                Err(_) => false,
            },
            Write::Reshell { at, len, seed } => {
                let solid_ref = self.model.solids[at].0;
                match edit(
                    &session,
                    ReshellSolid {
                        solid_ref,
                        len,
                        seed,
                    },
                ) {
                    Ok(row) => {
                        after.solids[at].1.shell = row.shell;
                        true
                    }
                    Err(_) => false,
                }
            }
            Write::Delete(at) => {
                let solid_ref = self.model.solids[at].0;
                match edit(&session, DeleteSolid { solid_ref }) {
                    Ok(()) => {
                        after.deleted.push(after.solids.remove(at).0);
                        true
                    }
                    Err(_) => false,
                }
            }
        };
        (after, done)
    }

    /// Writes one drawn commit on a process whose media crash at a seeded
    /// operation: one of the reads every open makes, or one of the appends,
    /// syncs and manifest replacements every commit makes (an open makes
    /// none). Then the power fails, and the cold home holds the model
    /// before the commit or after it, whole.
    fn cut(&mut self, trace: &mut Trace) {
        // The last process dies first: an armed open must meet the media,
        // never a live writer's lock.
        self.home = None;
        self.disk.crash();
        let effect = match self.rng.index(3) {
            0 => FaultEffect::CrashBefore,
            1 => FaultEffect::CrashAfter,
            _ => FaultEffect::TornWrite {
                keep: self.rng.index(64 << 10),
            },
        };
        let write = self.draw();
        let appends = if matches!(write, Write::Chunked { .. }) {
            5
        } else {
            1
        };
        let plan = match self.rng.index(4) {
            0 => FaultPlan::crash_at_step(1 + self.rng.below(OPEN_OPS), effect),
            1 => FaultPlan::crash_at(MediaOp::Append, 1 + self.rng.below(appends), effect),
            2 => FaultPlan::crash_at(MediaOp::Sync, 1, effect),
            _ => FaultPlan::crash_at(MediaOp::AtomicReplace, 1 + self.rng.below(2), effect),
        };
        trace.note(format_args!("cut by {plan:?}"));
        let before = self.disk.crashes();
        let opened = worth_query_open::HomeBuilder::<Crashes>::new(
            RamMedia::with_faults(&self.disk, plan),
            config(),
        )
        .open();
        let fired = |world: &Self| world.disk.crashes() > before;
        let home = match opened {
            Ok((home, _)) => home,
            Err(error) => {
                assert!(
                    fired(self),
                    "only the injected fault fails an open: {error:?}"
                );
                trace.note("crashed in its open");
                self.coverage.open_faults += 1;
                return self.lose_power();
            }
        };
        self.home = Some(home);
        self.stale = true;
        let (after, done) = self.write(&write);
        trace.note(format_args!("acknowledged: {done}"));
        if fired(self) {
            self.coverage.commit_faults += 1;
        } else {
            assert!(done, "a commit no fault met lands");
            self.coverage.unfired += 1;
        }
        self.lose_power();
        if done || self.holds(&after) {
            self.model = after;
            if matches!(write, Write::Chunked { .. }) {
                self.landed_chunked();
            }
        }
        self.check();
    }

    fn lose_power(&mut self) {
        self.home = None;
        self.disk.crash();
        self.home = Some(open(RamMedia::new(&self.disk)));
        self.stale = true;
    }

    /// Writes `write` on a process no fault meets.
    fn commit(&mut self, write: &Write) {
        let (after, done) = self.write(write);
        assert!(done, "a fault-free commit lands");
        self.model = after;
        if matches!(write, Write::Chunked { .. }) {
            self.landed_chunked();
        }
    }

    /// Runs `steps` drawn steps, then the chunked commits the draws left,
    /// a commit of shells past what one replica transfer holds (on a run
    /// with chunked commits), and the closing checks. Returns what the run
    /// met.
    pub fn run(mut self, steps: usize, trace: &mut Trace) -> Coverage {
        for step in 0..steps {
            let kind = self.rng.weighted(&[5, 2, 2, 2, 2, 2]);
            trace.op(step, kind);
            match kind {
                0 => {
                    let write = self.draw();
                    self.commit(&write);
                }
                1 => self.cut(trace),
                2 => self.sweep(),
                3 => self.archive_step(),
                4 => self.replicate(),
                _ => {
                    self.lose_power();
                    self.check();
                }
            }
        }
        let chunked = self.chunked > 0 || self.coverage.chunked > 0;
        while self.chunked > 0 {
            let write = self.chunked();
            self.commit(&write);
        }
        if chunked {
            // Ships in parts, as a tail or within a fresh base.
            self.commit(&Write::Solids {
                name: "hull",
                len: (17 * MIB) as u32,
                count: 2,
                first_seed: 0,
            });
        }
        self.check();
        self.replicate();
        self.archive_step();
        self.restore();
        self.coverage
    }
}
