mod peer;
use crate::{lease, projection::Routes, ConnectionId, Error, Identity, Progress};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use peer::Peer;
use std::{collections::BTreeMap, io::Write, sync::Arc, time::Duration};
use worth_http::{Declares, SlabReactor, WorthProgram, WorthQuery};
use worth_query_host::{
    BranchId, Home, PrincipalId, PrincipalStatus, ReportConnection, Session, Timestamp,
    WorthObservedChannel,
};

type Enroll<P> = fn(&Session<P>, Timestamp) -> Result<ReportConnection, worth_query_host::Error>;
type Mapper = dyn Fn(&[u8]) -> Option<Vec<u8>> + Send + Sync;

pub struct WorthNetServer<P> {
    pub(crate) core: SlabReactor<Peer>,
    service: Service<P>,
}
struct Service<P> {
    home: Home<P>,
    tls: Arc<rustls::ServerConfig>,
    map: Box<Mapper>,
    signer: Ed25519KeyPair,
    routes: Routes<P>,
    channels: BTreeMap<&'static str, (BranchId, Enroll<P>)>,
    sites: BTreeMap<[u8; 32], (worth_query_host::ReplicaSite, crate::ReplicaRegistration)>,
    capacity: usize,
    draining: bool,
    managed: bool,
}

impl<P: WorthProgram> Service<P> {
    fn active(&self, key: &[u8]) -> Result<PrincipalId, Error> {
        let (id, status) = self.home.governance().find_principal(key)?;
        if status != PrincipalStatus::Active {
            return Err(Error::Unauthorized);
        }
        Ok(id)
    }
    fn open_session(&self, key: &[u8]) -> Result<Session<P>, Error> {
        Ok(self.home.session(self.active(key)?)?)
    }
    fn connect(&self, core: &mut SlabReactor<Peer>, now: i64) -> Result<ConnectionId, Error> {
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
    /// Map verified leaf DER to a directory key. Use a distinct persistent
    /// Ed25519 seed per service for resume and lease signatures.
    pub fn new(
        home: Home<P>,
        identity: Identity,
        map: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + Sync + 'static,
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
            signer,
            routes: Routes::new(),
            channels: BTreeMap::new(),
            sites: BTreeMap::new(),
            capacity,
            draining: false,
            managed: false,
        };
        Ok(Self {
            service,
            core: SlabReactor::new()?,
        })
    }
    /// Bind a dedicated replication purpose to this Home and deployment.
    pub fn serve_replica(
        &mut self,
        site: worth_query_host::ReplicaSite,
    ) -> Result<crate::ReplicaRegistration, Error> {
        let channel = self.home().replica_source(site.clone())?.channel();
        self.service.sites.retain(|_, (_, r)| !r.status().cancelled);
        if self.service.sites.contains_key(&channel)
            || self.service.sites.len() >= self.service.capacity
        {
            return Err(Error::Configuration);
        }
        let registration = crate::ReplicaRegistration::default();
        registration.wake_with(self.core.waker().clone());
        self.service
            .sites
            .insert(channel, (site, registration.clone()));
        Ok(registration)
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
        P: Declares<Q>,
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
        P: Declares<C>,
    {
        if self.service.channels.contains_key(C::NAME) {
            return Err(Error::Configuration);
        }
        self.service
            .channels
            .insert(C::NAME, (branch, Session::enroll_reporter::<C>));
        Ok(())
    }
    pub(crate) fn manage_transfers(&mut self) {
        self.service.managed = true;
    }
    pub(crate) fn home(&self) -> &Home<P> {
        &self.service.home
    }
    pub(crate) fn now(&self) -> Result<i64, Error> {
        Ok(self.home().clock()?.unix_micros())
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
        peer.blob(stream, data)?;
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
