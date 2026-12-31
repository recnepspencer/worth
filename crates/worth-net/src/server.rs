mod peer;
use crate::{lease, projection::Routes, ConnectionId, Error, Identity, NetPolicy, Progress};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use peer::Peer;
use std::{collections::BTreeMap, io::Write, sync::Arc, time::Duration};
use worth_http::{
    AuthenticatedCaller, Declares, Observed, Query, SlabReactor, WorthProgram, WorthQuery,
};
use worth_query_decl::lowering::{ProgramScope, WorthObservedChannel};
use worth_query_decl::{EntityId, Timestamp};
use worth_query_host::{BranchId, Home, Session};
use worth_query_ops::{OpsHome, OpsSessionExt, ReplicaSite, ReportConnection};

type Enroll<P> = fn(&Session<P>, Timestamp) -> Result<ReportConnection, worth_query_host::Error>;
type Mapper = dyn Fn(&[u8]) -> Option<AuthenticatedCaller> + Send + Sync;
type Standing = dyn Fn(&AuthenticatedCaller, Timestamp) -> bool + Send + Sync;

pub struct WorthNetServer<P: ProgramScope> {
    pub(crate) core: SlabReactor<Peer>,
    service: Service<P>,
}
struct Service<P: ProgramScope> {
    home: Home<P>,
    tls: Arc<rustls::ServerConfig>,
    map: Box<Mapper>,
    stands: Box<Standing>,
    signer: Ed25519KeyPair,
    routes: Routes<P>,
    channels: BTreeMap<&'static str, (BranchId, Enroll<P>)>,
    site: Option<ReplicaSite>,
    capacity: usize,
    policy: NetPolicy,
    draining: bool,
}

impl<P: WorthProgram> Service<P> {
    /// The caller's principal while its login, its expiry and its
    /// directory standing all hold, as HTTP judges the same caller.
    fn active(&self, caller: &AuthenticatedCaller, now: Timestamp) -> Result<EntityId, Error> {
        if !(self.stands)(caller, now) {
            return Err(Error::Unauthorized);
        }
        Ok(caller.principal_in(&self.home, now)?)
    }
    fn open_session(
        &self,
        caller: &AuthenticatedCaller,
        now: Timestamp,
    ) -> Result<Session<P>, Error> {
        let session = self.home.session(self.active(caller, now)?)?;
        Ok(session.with_purpose(caller.purpose))
    }
    fn connect(&self, core: &mut SlabReactor<Peer>, now: Timestamp) -> Result<ConnectionId, Error> {
        if self.draining {
            return Err(Error::Draining);
        }
        if core.len() >= self.capacity {
            return Err(Error::Busy);
        }
        core.insert(Peer::new(self.tls.clone(), now)?)
            .map_err(Into::into)
    }
}

impl<P: WorthProgram> WorthNetServer<P> {
    /// Map verified leaf DER to the caller it authenticates: every stream
    /// the peer opens acts for that caller's purpose and closes at its
    /// expiry. Use a distinct persistent Ed25519 seed per service for
    /// resume and lease signatures.
    pub fn new(
        home: Home<P>,
        identity: Identity,
        map: impl Fn(&[u8]) -> Option<AuthenticatedCaller> + Send + Sync + 'static,
        signing_seed: [u8; 32],
        capacity: usize,
    ) -> Result<Self, Error> {
        if capacity == 0 {
            return Err(Error::Configuration);
        }
        let signer =
            Ed25519KeyPair::from_seed_unchecked(&signing_seed).map_err(|_| Error::Configuration)?;
        let service = Service {
            home,
            tls: identity.server()?,
            map: Box::new(map),
            stands: Box::new(|_, _| true),
            signer,
            routes: Routes::new(),
            channels: BTreeMap::new(),
            site: None,
            capacity,
            policy: NetPolicy::default(),
            draining: false,
        };
        Ok(Self {
            service,
            core: SlabReactor::new()?,
        })
    }
    /// Configure the server before admitting peers or starting the daemon.
    pub fn with_policy(mut self, policy: NetPolicy) -> Result<Self, Error> {
        policy.validate()?;
        if !self.core.is_empty() {
            return Err(Error::Configuration);
        }
        self.service.policy = policy;
        Ok(self)
    }
    pub(crate) fn policy(&self) -> NetPolicy {
        self.service.policy
    }

    /// Asks `stands` whether an admitted caller's login still stands, as
    /// `HttpAuthenticator::is_session_active` does for HTTP: before each
    /// command and write, so answer from memory. A caller it refuses has
    /// its connection revoked. Expiry is enforced whatever this returns.
    pub fn judge_logins(
        &mut self,
        stands: impl Fn(&AuthenticatedCaller, Timestamp) -> bool + Send + Sync + 'static,
    ) {
        self.service.stands = Box::new(stands);
    }
    /// Bind a dedicated replication purpose to this Home and deployment.
    pub fn serve_replica(&mut self, site: ReplicaSite) -> Result<(), Error> {
        if self.service.site.is_some() {
            return Err(Error::Configuration);
        }
        OpsHome::new(self.home()).replica_source(site.clone())?;
        self.service.site = Some(site);
        Ok(())
    }
    pub fn verifying_key(&self) -> Vec<u8> {
        self.service.signer.public_key().as_ref().to_vec()
    }
    /// Register the decoder under the program's declared query name.
    /// A peer can subscribe once per connection.
    pub fn register<Q: WorthQuery>(
        &mut self,
        decode: impl Fn(&[u8]) -> Option<Q> + Send + Sync + 'static,
    ) -> Result<(), Error>
    where
        P: Declares<Query, Q>,
    {
        self.service.routes.register(decode)
    }
    /// Expose a declared report channel on a server-selected branch.
    /// The worker never supplies a branch or a principal.
    pub fn register_report<C: WorthObservedChannel>(
        &mut self,
        branch: BranchId,
    ) -> Result<(), Error>
    where
        P: Declares<Observed, C>,
    {
        if self.service.channels.contains_key(C::NAME) {
            return Err(Error::Configuration);
        }
        self.service
            .channels
            .insert(C::NAME, (branch, Session::enroll_reporter::<C>));
        Ok(())
    }
    pub(crate) fn home(&self) -> &Home<P> {
        &self.service.home
    }
    pub(crate) fn now(&self) -> Result<Timestamp, Error> {
        Ok(self.home().clock()?)
    }
    pub fn connect(&mut self) -> Result<ConnectionId, Error> {
        let now = self.now()?;
        self.service.connect(&mut self.core, now)
    }
    pub fn disconnect(&mut self, id: ConnectionId) {
        self.core.disconnect(id)
    }
    pub fn parked_bytes(&self) -> usize {
        self.core.parked_bytes()
    }
    pub fn wait(&mut self, bound: Option<Duration>) -> Result<bool, Error> {
        let timeout = self.core.next_timeout(self.now()?, Peer::deadline);
        Ok(self.core.wait(bound.into_iter().chain(timeout).min())?)
    }
    /// Queue one application-supplied chunk for an authorized subscriber.
    pub fn blob_chunk(&mut self, id: ConnectionId, stream: u32, data: &[u8]) -> Result<(), Error> {
        if self.service.draining {
            return Err(Error::Draining);
        }
        let peer = self.core.get_mut(id)?;
        peer.blob(stream, data, self.service.policy.blob_chunks)?;
        self.core.waker().wake().map_err(|_| Error::Transport)
    }
    /// One readiness event. With no writable edge, retain plaintext so
    /// priority and authorization can change before the next record.
    pub fn step(
        &mut self,
        id: ConnectionId,
        input: &[u8],
        out: Option<&mut dyn Write>,
    ) -> Result<Progress, Error> {
        let now = self.now()?;
        self.core.step(id, |peer, waker, scratch| {
            peer.drive(&mut self.service, waker, now, input, out, scratch)
        })
    }
    pub(crate) fn accept(&mut self, listener: &mio::net::TcpListener) -> Result<(), Error> {
        let now = self.now()?;
        self.core.accept_ready(
            now,
            || listener.accept().map(|(io, _)| io),
            |core| match self.service.connect(core, now) {
                Ok(id) => Ok(Some(id)),
                Err(Error::Busy | Error::Draining) => Ok(None),
                Err(e) => Err(e),
            },
        )
    }
    pub(crate) fn drain(&mut self) {
        self.core.stop_accepting();
        self.service.draining = true;
    }
}
