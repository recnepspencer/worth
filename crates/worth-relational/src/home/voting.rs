//! Leadership starts with a committed incarnation, including any inherited
//! suffix. Only then can the regular Home replay and admission doors open.
use super::{declarations::Declarations, open::replay_prefix, Home, HomeConfig};
use crate::commit::{DbRoot, LoggedDelta, RootDelta};
use crate::lifecycle::LeaderAdmission;
use crate::pages::Pages;
use crate::{Error, Schema};
use std::sync::{atomic::Ordering, Arc};
use worth_store::{ClusterConfig, ClusterStore, StoreSource, Voter};
use worth_value::encode_column;

mod snapshot;
// Microseconds. Leave room for the bounded transport round and local sync.
const WINDOW: u64 = 10_000_000;
fn ceiling(clock: u64) -> Result<u64, Error> {
    clock
        .checked_add(WINDOW)
        .filter(|v| i64::try_from(*v).is_ok())
        .ok_or(Error::HomeClosed)
}
impl HomeConfig {
    fn voting_store(&self) -> worth_store::StoreConfig {
        let clock = self.clock.clone();
        self.store()
            .with_voter_clock(move || u64::try_from(clock.wall().ok()?.unix_micros()).ok())
    }
    pub fn open_voter(
        &self,
        source: StoreSource,
        member: ClusterConfig,
        create: bool,
    ) -> Result<ClusterStore, Error> {
        Ok(ClusterStore::start(
            source,
            self.voting_store(),
            member,
            create,
        )?)
    }
    pub fn open_deployment(
        &self,
        source: StoreSource,
        member: ClusterConfig,
        mode: worth_store::DirectoryMode,
        archive: Option<u64>,
    ) -> Result<ClusterStore, Error> {
        Ok(ClusterStore::start_deployment(
            source,
            self.voting_store(),
            member,
            mode,
            archive,
        )?)
    }
    fn deployment_clock(&self) -> Result<u64, Error> {
        u64::try_from(self.clock.wall()?.unix_micros()).map_err(|_| Error::HomeClosed)
    }
}
impl Home {
    pub fn campaign(voter: Arc<Voter>, schema: Schema, config: HomeConfig) -> Result<Self, Error> {
        let declarations = Declarations::installed(&schema)?;
        let token = voter.elect()?;
        let home = Self::recover_elected(&voter, &token, schema, config, declarations)
            .inspect_err(|_| {
                let _resigned = voter.resign(&token);
            })?;
        home.shared
            .admission
            .leader
            .set(LeaderAdmission::new(voter, token))
            .map_err(|loan| {
                let _resigned = loan.resign();
                Error::Poisoned
            })?;
        Ok(home)
    }
    fn recover_elected(
        voter: &Voter,
        token: &worth_store::ClusterLeaderToken,
        schema: Schema,
        config: HomeConfig,
        declarations: Declarations,
    ) -> Result<Self, Error> {
        let prev = voter.status()?.last_durable;
        let start = voter
            .inherited_floor(token)?
            .max(config.deployment_clock()?);
        let clock = i64::try_from(start).map_err(|_| Error::HomeClosed)?;
        let delta = RootDelta::Incarnation {
            number: token.term(),
            declarations: declarations.binding,
            bootstrap: None,
        };
        let bytes = encode_column(&LoggedDelta { clock, delta })?;
        let barrier = voter.propose(token, prev, ceiling(start)?, &bytes.into_vec(), &[])?;
        let last = barrier.point().lsn;
        let (storage, reader) = voter.recovery(token)?;
        let pages = Pages::recovering(reader);
        let (mut root, mut floor, through) =
            if let Some((top, through)) = voter.restore_snapshot(token)? {
                let (root, floor) =
                    super::checkpoint::load(&pages, config.home, &[top], declarations, None)?
                        .ok_or(Error::Poisoned)?;
                (root, floor, through)
            } else {
                (DbRoot::genesis(&schema, config.home, &pages)?, i64::MIN, 0)
            };
        for lsn in through + 1..=last {
            let record = voter.record(token, lsn)?;
            let replay = replay_prefix(
                (root, floor),
                &[record],
                &schema,
                declarations,
                lsn > 1,
                None,
            )?;
            root = replay.root;
            floor = replay.clock;
        }
        voter.authorize(token)?;
        Self::assemble(storage, schema, config, declarations, root, (last, floor))
    }
    pub fn is_voter(&self) -> bool {
        self.shared.admission.leader.get().is_some()
    }
    pub(super) fn leader(&self) -> Result<&LeaderAdmission, Error> {
        self.shared.admission.leader.get().ok_or(Error::HomeClosed)
    }
    pub fn archive_voter(
        &self,
        archive: &mut worth_store::BackupArchive,
        tip: worth_store::RangeReceipt,
        limits: worth_store::RecoveryLimits,
    ) -> Result<worth_store::RangeReceipt, Error> {
        self.confirm_applied(self.leader()?)?;
        let (voter, token) = self.leader()?.storage();
        Ok(archive.voter_step(voter, token, tip, self.applied()?, limits)?)
    }
    pub fn synchronize_voters(&self) -> Result<(), Error> {
        self.leader()?.synchronize()
    }
    pub fn resign(&self) -> Result<(), Error> {
        self.leader()?.resign()
    }
    pub fn applied(&self) -> Result<u64, Error> {
        self.leader()?.check()?;
        Ok(self.shared.synced.load(Ordering::Acquire))
    }
    pub fn read_fence(&self) -> Result<(), Error> {
        let Some(leader) = self.shared.admission.leader.get() else {
            return Ok(());
        };
        self.confirm_applied(leader)?;
        self.ensure_clock()?;
        self.now().map(drop)
    }
    fn confirm_applied(&self, leader: &LeaderAdmission) -> Result<(), Error> {
        let index = leader.read()?;
        if self.shared.synced.load(Ordering::Acquire) >= index {
            return leader.check();
        }
        let mut writer = self.writer()?;
        while self.shared.synced.load(Ordering::Acquire) < index {
            leader.check()?;
            writer = self
                .shared
                .shown
                .wait(writer)
                .map_err(|_| Error::Poisoned)?;
            if writer.poisoned {
                return Err(Error::Poisoned);
            }
        }
        leader.check()
    }
    pub(super) fn clock_expired(&self) -> Result<bool, Error> {
        Ok(self.shared.config.deployment_clock()? > self.leader()?.ceiling()?)
    }
    pub(super) fn reservation(&self) -> Result<u64, Error> {
        let wall = self.shared.config.deployment_clock()?;
        let floor = self.leader()?.ceiling()?;
        if wall > floor {
            ceiling(wall)
        } else {
            Ok(floor)
        }
    }
}
