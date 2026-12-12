//! One outstanding request per authenticated connection. The session waits
//! without holding any writer, disclosure or reactor lock. Disconnect,
//! saturation and timeout all take the same local re-open path.
use super::{
    Core, Digest, MatchedPrefix, ReadReplica, ReplicaPoint, ReplicaSite, ReplicaSource,
    ReseedReason,
};
use crate::{home::Fenced, EntityId, Error, Value};
use std::{
    sync::{
        mpsc::{sync_channel, SyncSender},
        Arc, Mutex, Weak,
    },
    time::Duration,
};
use worth_relational::ReplicaGrant;
use worth_value::{decode_admitted, encode_column, DecodeBudget};
type Row = Option<Vec<Option<Option<Value>>>>;
struct Pending {
    digest: Digest,
    request: Option<Vec<u8>>,
    send: SyncSender<Vec<u8>>,
}
#[derive(Default)]
struct Lane {
    applied: Option<MatchedPrefix>,
    sequence: u64,
    pending: Option<Pending>,
}
pub(crate) struct Route {
    lane: Mutex<Lane>,
    site: ReplicaSite,
    channel: Digest,
    connection: Digest,
    principal: EntityId,
    wake: Box<dyn Fn() + Send + Sync>,
}
pub struct ReplicaConnection {
    core: Weak<Core>,
    route: Arc<Route>,
}
impl<P> ReplicaSource<'_, P> {
    pub fn connect(
        &self,
        principal: EntityId,
        connection: Digest,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<ReplicaConnection, Error> {
        self.authorize(principal)?;
        let route = Arc::new(Route {
            lane: Mutex::default(),
            site: self.site.clone(),
            channel: self.channel(),
            connection,
            principal,
            wake: Box::new(wake),
        });
        let core = &self.home.core;
        {
            let mut routes = core.replica.lock()?;
            routes.retain(|r| r.upgrade().is_some_and(|old| old.channel != route.channel));
            routes.push(Arc::downgrade(&route));
        }
        Ok(ReplicaConnection {
            core: Arc::downgrade(core),
            route,
        })
    }
}
impl ReplicaConnection {
    pub fn current(&self) -> Result<bool, Error> {
        let Some(core) = self.core.upgrade() else {
            return Ok(false);
        };
        Ok(self.route.current(&core))
    }
    /// Only a source-authenticated receipt on this active route can move
    /// placement. A status observation or peer-supplied offset cannot.
    pub fn acknowledge<P>(
        &self,
        source: &ReplicaSource<'_, P>,
        receipt: &[u8],
        expected: Option<ReplicaPoint>,
    ) -> Result<(), Error> {
        if self.route.channel != source.channel() || !self.route.current(&source.home.core) {
            return Err(Error::ReplicaRole);
        }
        let point = source.resume(receipt)?;
        if expected.is_some() && expected != point.map(MatchedPrefix::point) {
            return Err(Error::ReplicaRole);
        }
        if expected.is_none() && point.is_some() {
            source.verify_tail()?;
        }
        self.route.lane.lock()?.applied = point;
        if point.is_some() {
            source
                .home
                .core
                .replica_reseed
                .lock()?
                .remove(&self.route.channel);
        }
        Ok(())
    }
    /// Withdraw a route without invalidating the durable follower receipt.
    pub fn suspend(&self) -> Result<(), Error> {
        let mut lane = self.route.lane.lock()?;
        lane.applied = None;
        lane.pending = None;
        Ok(())
    }
    pub fn require_reseed(&self, reason: ReseedReason) -> Result<(), Error> {
        let core = self.core.upgrade().ok_or(Error::ReplicaRole)?;
        if !self.route.current(&core) {
            return Err(Error::ReplicaRole);
        }
        self.suspend()?;
        core.replica_reseed
            .lock()?
            .insert(self.route.channel, reason);
        Ok(())
    }
    pub fn take_request(&self) -> Result<Option<Vec<u8>>, Error> {
        Ok(self
            .route
            .lane
            .lock()?
            .pending
            .as_mut()
            .and_then(|p| p.request.take()))
    }
    pub fn answer(&self, bytes: &[u8]) -> Result<(), Error> {
        let (digest, response) = bytes.split_first_chunk::<32>().ok_or(Error::ReplicaRole)?;
        let mut lane = self.route.lane.lock()?;
        if lane
            .pending
            .as_ref()
            .is_some_and(|p| p.digest == *digest && p.request.is_none())
            && let Some(p) = lane.pending.take()
        {
            drop(p.send.try_send(response.to_vec()));
        }
        Ok(())
    }
}
impl Drop for ReplicaConnection {
    fn drop(&mut self) {
        if let Some(core) = self.core.upgrade()
            && let Ok(mut route) = core.replica.lock()
        {
            route.retain(|r| !r.ptr_eq(&Arc::downgrade(&self.route)));
        }
        if let Ok(mut slot) = self.route.lane.lock() {
            slot.pending = None;
            slot.applied = None;
        }
    }
}
impl Route {
    pub(crate) fn current(self: &Arc<Self>, core: &Core) -> bool {
        core.replica
            .lock()
            .is_ok_and(|routes| routes.iter().any(|r| r.ptr_eq(&Arc::downgrade(self))))
            && self.site.authorize(core, self.principal).is_ok()
    }
    pub(crate) fn request(&self, core: &Core, fenced: &Fenced, id: EntityId) -> Option<(Row, i64)> {
        let audience = fenced.view.audience();
        let at = audience.at().unix_micros();
        let expiry = at.saturating_add(2_000_000);
        let (send, receive) = sync_channel(1);
        let digest = {
            let mut lane = self.lane.lock().ok()?;
            let point = core.rel.shown_prefix(&fenced.view, lane.applied?).ok()??;
            if lane.pending.is_some() {
                return None;
            }
            lane.sequence = lane.sequence.checked_add(1)?;
            let data = ReplicaGrant::encode(
                &fenced.view,
                point,
                self.connection,
                lane.sequence,
                id,
                expiry,
            )
            .ok()?;
            let digest = self.site.tag(b"single read", &self.channel, &data);
            lane.pending = Some(Pending {
                digest,
                request: Some([digest.as_slice(), &data].concat()),
                send,
            });
            digest
        };
        (self.wake)();
        let Ok(bytes) = receive.recv_timeout(Duration::from_millis(500)) else {
            let mut lane = self.lane.lock().ok()?;
            if lane.pending.as_ref().is_some_and(|p| p.digest == digest) {
                // Stop placement until this peer proves progress again.
                lane.pending = None;
                lane.applied = None;
            }
            return None;
        };
        let (tag, row) = bytes.split_first_chunk::<32>()?;
        if *tag != self.site.tag(b"disclosed response", &digest, row) {
            return None;
        }
        Some((decode_admitted(row, DecodeBudget::STORED).ok()?, expiry))
    }
}

impl<P> ReadReplica<P> {
    pub fn challenge(&self) -> Result<Digest, Error> {
        Ok(self.inner.rel.challenge(&self.site().key)?)
    }
    pub fn connected(&self, nonce: Digest, server: Digest) -> Result<(), Error> {
        Ok(self.inner.rel.connected(nonce, server)?)
    }
    pub fn follows(&self, connection: Digest) -> bool {
        self.inner.rel.follows(connection)
    }
    pub fn disconnect(&self, connection: Digest) {
        self.inner.rel.disconnect(connection)
    }
    pub fn respond(&self, request: &[u8]) -> Result<Vec<u8>, Error> {
        let (digest, _) = request
            .split_first_chunk::<32>()
            .ok_or(Error::ReplicaRole)?;
        let grant = self.inner.rel.admit(&self.site().key, request)?;
        let layout = self.inner.lowered.layout(grant.row().table())?;
        let row: Row = grant
            .fields(&layout.field_aspects())?
            .map(|(_, fields)| {
                layout
                    .slots
                    .iter()
                    .zip(fields)
                    .map(|(slot, field)| {
                        Ok::<_, Error>(slot.disclosed(field)?.map(|f| f.value().cloned()))
                    })
                    .collect::<Result<_, Error>>()
            })
            .transpose()?;
        let bytes = encode_column(&row)?.into_vec();
        let tag = self.site().tag(b"disclosed response", digest, &bytes);
        Ok([digest.as_slice(), &tag, &bytes].concat())
    }
}
