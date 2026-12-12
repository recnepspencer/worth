//! Operator topology stays outside principal sessions. A new election
//! installs a new Core. Outstanding sessions retain the old, revoked loan.
use super::{backup, Core, Home, ScheduleRegistry};
use crate::schema::Lowered;
use crate::{ClusterStatus, DriveReport, Error, FencedProvider, HomeConfig, MemberKey};
use std::sync::{Arc, Mutex, OnceLock};
use worth_query_decl::{ProgramDecl, WorthProgram};
use worth_store::{ClusterConfig, ClusterGenesis, DirectoryMode, StoreSource, Voter};

type Exchange = dyn Fn(MemberKey, &[u8]) -> Option<Vec<u8>> + Send + Sync;
/// Trusted transport endpoint. Keep it with the authenticated driver.
/// The sender comes from the pinned connection, never the message.
pub struct VoterPort(Arc<OnceLock<Arc<Exchange>>>);
impl VoterPort {
    pub const MAX_PACKET: usize = Voter::MAX_PACKET;
    pub fn receive(&self, authenticated: MemberKey, bytes: &[u8]) -> Option<Vec<u8>> {
        self.0.get()?(authenticated, bytes)
    }
}

pub struct VoterDeployment {
    cluster: [u8; 32],
    members: [MemberKey; 3],
    local: MemberKey,
    mode: DirectoryMode,
    archive: Option<u64>,
    custody: Option<(worth_store::VoterWitness, [MemberKey; 3])>,
    exchange: Arc<Exchange>,
    port: Arc<OnceLock<Arc<Exchange>>>,
}
impl VoterDeployment {
    /// Supply the original independent enrollment and its fixed roster of
    /// public pins in sorted member order. Missing custody refuses the open.
    #[must_use]
    pub fn with_witness(
        mut self,
        witness: worth_store::VoterWitness,
        pins: [MemberKey; 3],
    ) -> Self {
        self.custody = Some((witness, pins));
        self
    }
    /// Apply the same local retention cap to each provisioned voter.
    #[must_use]
    pub fn retain_archive(mut self, bytes: u64) -> Self {
        self.archive = Some(bytes);
        self
    }
    /// A fresh cluster id binds one deployment, release and lineage.
    /// The caller authenticates and pins both ends of each exchange.
    pub fn new(
        cluster: [u8; 32],
        members: [MemberKey; 3],
        local: MemberKey,
        mode: DirectoryMode,
        exchange: impl Fn(MemberKey, &[u8]) -> Option<Vec<u8>> + Send + Sync + 'static,
    ) -> (Self, VoterPort) {
        let port = Arc::new(OnceLock::new());
        (
            Self {
                cluster,
                members,
                local,
                mode,
                archive: None,
                custody: None,
                exchange: Arc::new(exchange),
                port: port.clone(),
            },
            VoterPort(port),
        )
    }
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct VoterStatus {
    pub store: ClusterStatus,
    pub ready: bool,
    pub applied: Option<u64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CampaignStatus {
    Ready,
    Unavailable,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrainStatus {
    Drained,
    AlreadyFollower,
    /// Local admission stopped, but no current successor confirmed leadership.
    NoSuccessor,
}

pub struct VotingHome<P>(Arc<Running<P>>);
struct Running<P> {
    voter: Arc<Voter>,
    config: HomeConfig,
    program: ProgramDecl,
    lowered: Arc<Lowered>,
    schedules: Arc<ScheduleRegistry>,
    running: Mutex<Option<Home<P>>>,
    election: Mutex<()>,
}
impl<P: WorthProgram> VotingHome<P> {
    pub(crate) fn open(
        source: StoreSource,
        deployment: VoterDeployment,
        program: ProgramDecl,
        lowered: Lowered,
        config: HomeConfig,
        schedules: ScheduleRegistry,
    ) -> Result<Self, Error> {
        let VoterDeployment {
            cluster,
            members,
            local,
            mode,
            exchange,
            port,
            archive,
            custody,
        } = deployment;
        let (witness, witnesses) = custody.ok_or(worth_store::Error::VoterRollback)?;
        let genesis = ClusterGenesis {
            cluster_id: cluster,
            members,
            witnesses,
            epoch_floor: 0,
            home: config.home,
            lineage: worth_relational::recovery_lineage(config.home, cluster),
            release: backup::release(&program, cluster),
        };
        let member = witness.bind(ClusterConfig::new(genesis, local)?)?;
        let store = config
            .relational()
            .open_deployment(source, member, mode, archive)?;
        let this = Arc::new(Running {
            voter: Arc::new(Voter::new(store, exchange)?),
            config,
            program,
            lowered: Arc::new(lowered),
            schedules: Arc::new(schedules),
            running: Mutex::default(),
            election: Mutex::default(),
        });
        let weak = Arc::downgrade(&this);
        port.set(Arc::new(move |peer, bytes| {
            let owner = Self(weak.upgrade()?);
            owner
                .0
                .voter
                .receive(peer, bytes, &|| {
                    matches!(owner.campaign(), Ok(CampaignStatus::Ready))
                })
                .ok()
        }))
        .map_err(|_| Error::ReplicaRole)?;
        Ok(Self(this))
    }

    pub fn campaign(&self) -> Result<CampaignStatus, Error> {
        let _campaign = self.0.election.try_lock().map_err(|_| Error::NotLeader)?;
        self.0.running.lock()?.take();
        self.campaign_inner()
    }
    fn campaign_inner(&self) -> Result<CampaignStatus, Error> {
        let config = self
            .0
            .config
            .relational()
            .archive_program(self.0.program.name(), self.0.program.version());
        let rel = match worth_relational::Home::campaign(
            self.0.voter.clone(),
            self.0.lowered.schema.clone(),
            config,
        ) {
            Ok(rel) => rel,
            Err(worth_relational::Error::Store(worth_store::Error::ForeignCommit)) => {
                return Ok(CampaignStatus::Unavailable)
            }
            Err(e) => return Err(e.into()),
        };
        let result = self.activate(rel.clone());
        if result.is_err() {
            let _resigned = rel.resign();
        }
        result
    }
    fn activate(&self, rel: worth_relational::Home) -> Result<CampaignStatus, Error> {
        let core = Core::attach(
            rel,
            self.0.program.clone(),
            self.0.lowered.clone(),
            self.0.config.clone(),
        )?;
        let home = Home::from_core(core, self.0.schedules.clone())?;
        home.core.rel.read_fence()?;
        *self.0.running.lock()? = Some(home);
        Ok(CampaignStatus::Ready)
    }
    /// Trusted operator handle. Every call remains bound to this election.
    pub fn leader(&self) -> Result<Home<P>, Error> {
        let home = self.0.running.lock()?.clone().ok_or(Error::NotLeader)?;
        home.core.rel.read_fence().map_err(|e| {
            if let worth_relational::Error::Store(worth_store::Error::ClockAhead) = e {
                Error::from(e)
            } else {
                Error::NotLeader
            }
        })?;
        Ok(home)
    }
    pub fn status(&self) -> Result<VoterStatus, Error> {
        let serving = self.leader().is_ok();
        let applied = self
            .0
            .running
            .lock()?
            .as_ref()
            .and_then(|h| h.core.rel.applied().ok());
        let store = self.0.voter.status()?;
        let ready = store.leader && applied == Some(store.committed.lsn) && serving;
        Ok(VoterStatus {
            store,
            ready,
            applied,
        })
    }

    pub fn drive_effects(
        &self,
        destination: u64,
        provider: &impl FencedProvider,
        limit: usize,
    ) -> Result<DriveReport, Error> {
        let home = self.leader()?;
        let report = home.core.rel.drive_fenced(destination, provider, limit)?;
        home.core.due.notify();
        Ok(report)
    }
    pub fn archive_step(
        &self,
        archive: &mut crate::BackupArchive,
        tip: crate::RangeReceipt,
        limits: crate::RecoveryLimits,
    ) -> Result<crate::RangeReceipt, Error> {
        // Draining the sink must remain possible when pressure is
        // blocking renewal of the application clock reservation.
        let home = self.0.running.lock()?.clone().ok_or(Error::NotLeader)?;
        Ok(home.core.rel.archive_voter(&mut archive.0, tip, limits)?)
    }
    pub fn confirm_archive(
        &self,
        archive: &crate::BackupArchive,
        tip: crate::RangeReceipt,
        limits: crate::RecoveryLimits,
    ) -> Result<(), Error> {
        Ok(self.0.voter.confirm_archive(&archive.0, tip, limits)?)
    }
    pub fn synchronize(&self) -> Result<(), Error> {
        let home = self.0.running.lock()?.clone().ok_or(Error::NotLeader)?;
        home.core.rel.synchronize_voters()?;
        Ok(())
    }
    pub fn drain(&self) -> Result<DrainStatus, Error> {
        let _campaign = self.0.election.try_lock().map_err(|_| Error::NotLeader)?;
        let Some(home) = self.0.running.lock()?.take() else {
            return Ok(DrainStatus::AlreadyFollower);
        };
        let term = self.0.voter.status()?.term;
        if home.core.rel.resign().is_err() {
            return Ok(DrainStatus::AlreadyFollower);
        }
        drop(home);
        if self.0.voter.handoff(term)? {
            Ok(DrainStatus::Drained)
        } else {
            Ok(DrainStatus::NoSuccessor)
        }
    }
}
