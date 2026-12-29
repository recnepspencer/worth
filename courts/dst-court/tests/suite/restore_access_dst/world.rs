//! One home on a failing disk, its forks, and the archive that follows it.

use std::sync::Arc;

use dst_court::{Rng, Trace};
use worth_authz::RebacPolicy;
use worth_home::{DeleteNote, ForkNote, ForkPlan, Home, HomeConfig};
use worth_id::{BranchId, HomeId};
use worth_relational::{DurabilityPolicy, Error, ForkGrantCeiling, MAIN};
use worth_store::{
    ArchivePlan, BackupArchive, BackupReceipt, BackupRequest, DirectoryMode, Error as StoreError,
    FaultPlan, RamDisk, RamMedia, RecoveryLimits, Store,
};
use worth_value::{ManualClock, Timestamp};

use super::access::{look, spend, Over, Seen, Sightings, STEP_UPS};
use super::authority::{add_item, ceiling, policy, schema, Cast, Edit};
use super::restored::Inspection;
use crate::suite::coverage::Coverage;
use crate::suite::power_loss::{crash_within, crashed};

const HOME: HomeId = HomeId::from_bytes([0xAC; 16]);
pub(super) const DEPLOYMENT: [u8; 32] = [2; 32];
pub(super) const RELEASE: [u8; 32] = [3; 32];
const FORKS: usize = 3;

pub(super) struct World {
    pub(super) rng: Rng,
    pub(super) coverage: Coverage,
    pub(super) clock: Arc<ManualClock>,
    pub(super) policy: RebacPolicy,
    pub(super) archive: BackupArchive,
    pub(super) base: BackupReceipt,
    pub(super) cast: Cast,
    pub(super) sightings: Sightings,
    /// The report an operator read last, for an acknowledgement.
    pub(super) read: Option<Inspection>,
    disk: RamDisk,
    home: Option<Home>,
    /// What the home showed last.
    pub(super) now: Seen,
    /// Whether a change of authority was tried since.
    tried: bool,
    /// The last record when a clean open deferred its incarnation, until
    /// a record follows it.
    deferred: Option<u64>,
}

impl World {
    /// A home whose people already hold something when its archive starts.
    pub(super) fn new(seed: u64, trace: &mut Trace) -> Self {
        let mut rng = Rng::new(seed);
        let disk = RamDisk::new();
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let policy = policy(&mut rng);
        trace.note(format_args!("under {policy:?}"));
        let (home, _) =
            open(&disk, FaultPlan::none(), &policy, &clock).expect("a fresh disk opens");
        let linked = rng.index(3);
        let (cast, _) = home
            .act(MAIN, |tx| Cast::assemble(tx, linked))
            .expect("the home takes its cast");
        for _ in 0..6 {
            let edit = cast.edit(&mut rng, &[MAIN]);
            trace.note(format_args!("holds {edit:?}"));
            home.act(MAIN, |tx| edit.write(tx))
                .expect("the home takes the edit");
        }
        let media = Arc::new(RamMedia::new(&RamDisk::new()));
        let mut archive =
            BackupArchive::on_media(media, DirectoryMode::CreateOnly).expect("the archive opens");
        let plan = ArchivePlan {
            archive_id: [4; 32],
            hold_bytes_cap: 1 << 24,
            max_frames_per_range: 64,
            request: BackupRequest {
                attempt: [5; 32],
                deployment: DEPLOYMENT,
                limits: RecoveryLimits::default(),
            },
        };
        let base = home
            .start_archive(&mut archive, plan, RELEASE)
            .expect("the archive starts");
        Store::activate_archive(home.archive_control(), &base).expect("the archive activates");
        let now = look(&home, &cast).expect("the home reads");
        let mut sightings = Sightings::default();
        sightings.record(base.cut.through, &now, false);
        sightings.record(home.last_lsn().get(), &now, false);
        Self {
            rng,
            coverage: Coverage::default(),
            clock,
            policy,
            archive,
            base,
            cast,
            sightings,
            read: None,
            disk,
            home: Some(home),
            now,
            tried: false,
            deferred: None,
        }
    }

    fn reopen(&mut self) {
        self.home = None;
        loop {
            let plan = if self.rng.chance(1, 2) {
                crash_within(&mut self.rng, 120)
            } else {
                FaultPlan::none()
            };
            match open(&self.disk, plan, &self.policy, &self.clock) {
                Ok((home, deferred)) => {
                    let last = home.last_lsn().get();
                    self.land_incarnation(last);
                    if deferred {
                        self.deferred = Some(last);
                    }
                    self.home = Some(home);
                    return;
                }
                Err(error) => assert!(crashed(&error), "the home did not reopen: {error:?}"),
            }
        }
    }

    /// Runs `act` on the home. A disk that failed under it is replaced by
    /// what survived, and the call has no result.
    pub(super) fn run<T>(
        &mut self,
        act: impl FnOnce(&Home, &mut BackupArchive) -> Result<T, Error>,
    ) -> Option<Result<T, Error>> {
        let home = self.home.as_ref().expect("the home is open");
        match act(home, &mut self.archive) {
            Err(error) if crashed(&error) => {
                self.coverage.note("crash under a step");
                self.reopen();
                None
            }
            result => Some(result),
        }
    }

    fn must<T>(&mut self, act: impl FnOnce(&Home) -> Result<T, Error>) -> Option<T> {
        self.run(|home, _| act(home))
            .map(|result| result.expect("the home accepts the call"))
    }

    /// Looks at the home again and answers what it showed before.
    fn sight(&mut self) -> Seen {
        let (lsn, seen) = loop {
            let home = self.home.as_ref().expect("the home is open");
            match look(home, &self.cast) {
                Ok(seen) => break (home.last_lsn().get(), seen),
                Err(error) if crashed(&error) => self.reopen(),
                Err(error) => panic!("the home does not read: {error:?}"),
            }
        };
        self.land_incarnation(lsn);
        let tried = std::mem::take(&mut self.tried);
        self.sightings.record(lsn, &seen, tried);
        std::mem::replace(&mut self.now, seen)
    }

    /// A deferred incarnation is the first record after its open, ahead of
    /// the change that wrote it, so it shows what the home showed before.
    fn land_incarnation(&mut self, last: u64) {
        if let Some(at) = self.deferred
            && last > at
        {
            self.sightings.opened_after(at);
            self.deferred = None;
        }
    }

    fn branches(&self) -> Vec<BranchId> {
        self.now.branches.iter().copied().collect()
    }

    pub(super) fn step(&mut self, step: usize, trace: &mut Trace) {
        match self.rng.weighted(&[14, 3, 4, 2, 2, 7, 4, 9, 1, 1, 1]) {
            0 => self.change(step, trace),
            1 => self.step_up(step, trace),
            2 => self.fork(step, trace),
            3 => self.delete_fork(step, trace),
            4 => self.undo(step, trace),
            5 => self.follow(step, trace),
            6 => self.inspect(step, trace),
            7 => self.restore(step, trace),
            8 => {
                trace.op(step, "checkpoint");
                match self.run(|home, _| home.checkpoint()) {
                    None | Some(Ok(_) | Err(Error::Store(StoreError::ArchiveBehind))) => {}
                    Some(Err(error)) => panic!("checkpoint: {error:?}"),
                }
            }
            9 => {
                trace.op(step, "restart");
                self.coverage.note("restart");
                self.reopen();
            }
            _ => {
                trace.op(step, "power loss");
                self.coverage.note("power loss");
                self.disk.crash();
                self.reopen();
            }
        }
        self.sight();
    }

    /// One commit of one to three changes of authority.
    fn change(&mut self, step: usize, trace: &mut Trace) {
        let branches = self.branches();
        let edits: Vec<Edit> = (0..1 + self.rng.index(3))
            .map(|_| self.cast.edit(&mut self.rng, &branches))
            .collect();
        trace.op(step, format_args!("commit {edits:?}"));
        self.tried = true;
        self.must(|home| {
            home.act(MAIN, |tx| edits.iter().try_for_each(|edit| edit.write(tx)))
                .map(drop)
        });
    }

    fn step_up(&mut self, step: usize, trace: &mut Trace) {
        let nonce = self.rng.below(STEP_UPS);
        let branches = self.branches();
        let branch = branches[self.rng.index(branches.len())];
        trace.op(step, format_args!("spend step-up {nonce} on {branch:?}"));
        let holder = self.cast.device_holder;
        if let Some(taken) = self.must(|home| spend(home, (branch, holder), nonce)) {
            let spent = self.now.spent.contains(&nonce);
            assert_eq!(taken, !spent, "step-up {nonce} was taken twice or never");
        }
    }

    /// Forks a branch. The fork keeps no allow beyond its ceiling.
    fn fork(&mut self, step: usize, trace: &mut Trace) {
        let branches = self.branches();
        if branches.len() > FORKS {
            return;
        }
        let from = branches[self.rng.index(branches.len())];
        let most = self.rng.chance(3, 4).then(|| ceiling(&mut self.rng));
        trace.op(step, format_args!("fork {from:?} clamped to {most:?}"));
        let plan = ForkPlan {
            ceiling: most.map_or_else(ForkGrantCeiling::inherit_all, ForkGrantCeiling::at_most),
            ..ForkPlan::from(DurabilityPolicy::PowerLossDurable)
        };
        let Some(fork) = self.must(|home| home.fork(from, plan, ForkNote::None)) else {
            return;
        };
        trace.note(format_args!("made {fork:?}"));
        self.sight();
        let on = |branch| {
            let rights = self.now.access.iter();
            let rights = rights.filter(move |right| right.1 == branch && right.3 == Over::Branch);
            rights.map(|right| (right.0, right.2))
        };
        let (source, kept) = (on(from).collect::<Vec<_>>(), on(fork).collect::<Vec<_>>());
        if let Some(most) = most {
            let beyond = kept.iter().find(|(_, ability)| !most.contains(*ability));
            assert_eq!(beyond, None, "a fork kept more than its ceiling");
            if source.iter().any(|right| !kept.contains(right)) {
                self.coverage.note("fork clamped");
            }
        }
        if kept.iter().any(|right| !source.contains(right)) {
            self.coverage.note("fork left an emergency denial behind");
        }
    }

    fn delete_fork(&mut self, step: usize, trace: &mut Trace) {
        let branches = self.branches();
        let branch = branches[self.rng.index(branches.len())];
        if branch == MAIN {
            return;
        }
        trace.op(step, format_args!("delete {branch:?}"));
        let deleted = self.must(|home| home.delete_branch(branch, None, DeleteNote::None));
        if deleted.is_some() {
            self.coverage.note("branch deleted");
        }
    }

    /// Commits a row beside a change of authority and rewinds the commit:
    /// the row goes and the authority stays.
    fn undo(&mut self, step: usize, trace: &mut Trace) {
        let edit = self.cast.edit(&mut self.rng, &[MAIN]);
        trace.op(step, format_args!("commit {edit:?}, then undo it"));
        self.tried = true;
        let written = self.must(|home| {
            home.act(MAIN, |tx| {
                add_item(tx)?;
                edit.write(tx)
            })
        });
        if written.is_none() {
            return;
        }
        self.sight();
        if self
            .must(|home| {
                home.undo(
                    &home.expected_head(MAIN).expect("observe history head"),
                    None,
                )
            })
            .is_some()
        {
            let before = self.sight();
            assert_eq!(self.now, before, "an undo moved authority");
            self.coverage.note("undo left authority alone");
        }
    }

    /// The archive takes at most a few of the records it lacks.
    fn follow(&mut self, step: usize, trace: &mut Trace) {
        let frames = *self.rng.pick(&[1, 2, 5, 64]).expect("the pool is full");
        trace.op(step, format_args!("archive up to {frames} records"));
        let mut followed = self.run(|home, archive| home.archive_step(archive, frames));
        if let Some(Err(Error::Store(StoreError::ArchiveLimit { required }))) = followed {
            // A power loss cut a longer range short: it is taken whole.
            trace.note(format_args!("archive {required} records"));
            self.coverage.note("interrupted range retried");
            followed = self.run(|home, archive| home.archive_step(archive, required));
        }
        if let Some(result) = followed {
            result.expect("the archive follows");
        }
    }

    /// Everything the archive has acknowledged, and how far that reaches.
    pub(super) fn archived(&mut self) -> Option<(worth_store::VerifiedChain, u64)> {
        let (status, last) = self.must(|home| {
            let status = Store::archive_status(home.archive_control())?;
            Ok((status, home.last_lsn().get()))
        })?;
        let tip = status.and_then(|status| status.acknowledged)?;
        if tip.through() < last {
            self.coverage.note("archive lagged");
        }
        let chain = self
            .archive
            .verify_chain(tip, RecoveryLimits::default())
            .expect("an acknowledged archive verifies");
        Some((chain, tip.through()))
    }
}

/// The home, and whether it deferred its incarnation to the first write.
fn open(
    disk: &RamDisk,
    plan: FaultPlan,
    policy: &RebacPolicy,
    clock: &Arc<ManualClock>,
) -> Result<(Home, bool), Error> {
    let config = HomeConfig::new(HOME, clock.clone());
    Home::open(RamMedia::with_faults(disk, plan), schema(policy), config)
        .map(|(home, report)| (home, !report.writer_active))
}
