//! One outstanding request per authenticated connection. The session waits
//! without holding any writer, disclosure or reactor lock. Disconnect,
//! saturation and timeout all take the same local re-open path.
use super::{Core, Digest, ReadReplica, ReplicaPoint, ReplicaSite, ReplicaSource};
use crate::home::ReplicaRow;
use crate::{home::Fenced, EntityId, Error};
use std::{
    sync::{
        mpsc::{sync_channel, SyncSender},
        Arc, Mutex, Weak,
    },
    time::Duration,
};
use worth_home::{ReplicaGrant, WorkLaneMask};
use worth_signal::DeliveryCursor;
use worth_value::{decode_admitted, encode_column, DecodeBudget};
struct Pending {
    digest: Digest,
    request: Option<Vec<u8>>,
    send: SyncSender<Vec<u8>>,
}
#[derive(Default)]
struct Lane {
    applied: Option<ReplicaPoint>,
    sequence: u64,
    pending: Option<Pending>,
}
pub(crate) struct Route {
    lane: Mutex<Lane>,
    site: ReplicaSite,
    channel: Digest,
    connection: Digest,
    principal: EntityId,
    wake: Arc<dyn Fn() + Send + Sync>,
}
pub struct ReplicaConnection {
    core: Weak<Core>,
    route: Arc<Route>,
    /// Wakes the connection once per publication it has not looked at yet.
    published: DeliveryCursor<WorkLaneMask>,
}
impl<P> ReplicaSource<'_, P> {
    /// `wake` runs when a reader asks this replica for a row, and on the
    /// first publication after the connection was last checked: the log
    /// reaches further, or its principal's authority moved. It should only
    /// schedule a step that checks [`ReplicaConnection::current`] first.
    pub fn connect(
        &self,
        principal: EntityId,
        connection: Digest,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<ReplicaConnection, Error> {
        self.authorize(principal)?;
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let published = self.home.core.rel.work_revisions();
        let publication = wake.clone();
        published
            .listen(move || publication())
            .map_err(worth_relational::Error::Signal)?;
        let route = Arc::new(Route {
            lane: Mutex::default(),
            site: self.site.clone(),
            channel: self.channel(),
            connection,
            principal,
            wake,
        });
        let core = &self.home.core;
        core.replica.lock()?.replace(&route, self.binding)?;
        Ok(ReplicaConnection {
            core: Arc::downgrade(core),
            route,
            published,
        })
    }
}
impl ReplicaConnection {
    /// Whether this connection may still ship. It first takes every
    /// publication so far, so one landing after the check wakes again.
    pub fn current(&self) -> Result<bool, Error> {
        self.take_published()?;
        let Some(core) = self.core.upgrade() else {
            return Ok(false);
        };
        Ok(self.route.current(&core))
    }
    fn take_published(&self) -> Result<(), Error> {
        (self.published.changed()).map_err(worth_relational::Error::Signal)?;
        Ok(())
    }
    /// Only a source-authenticated receipt on this active route can move
    /// placement. A status observation or peer-supplied offset cannot.
    pub fn acknowledge<P>(
        &self,
        source: &ReplicaSource<'_, P>,
        receipt: &[u8],
        expected: Option<ReplicaPoint>,
    ) -> Result<(), Error> {
        source.authorize(self.route.principal)?;
        let resume = source.resume(receipt)?;
        let mut routes = source.home.core.replica.lock()?;
        if self.route.channel != source.channel() || !routes.active(&self.route) {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        let mut lane = self.route.lane.lock()?;
        lane.applied = None;
        lane.pending = None;
        if let Some(resume) = resume {
            let point = resume.point;
            let whole = resume.is_whole();
            routes.confirm(source.binding, resume, expected)?;
            // A held prefix or have/need response moves nothing a reader may be delegated.
            if whole {
                lane.applied = Some(point);
            }
        } else if expected.is_none() {
            routes.reset()?;
        } else {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        Ok(())
    }

    pub fn next<P>(
        &self,
        source: &ReplicaSource<'_, P>,
        resume: &[u8],
    ) -> Result<Option<(ReplicaPoint, Vec<u8>)>, Error> {
        if self.route.channel != source.channel() {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        self.take_published()?;
        source.offer(self.route.principal, resume, Some(&self.route))
    }

    pub fn take_request(&self) -> Result<Option<Vec<u8>>, Error> {
        let core = self.core.upgrade().ok_or(worth_store::Error::ReplicaRole)?;
        let routes = core.replica.lock()?;
        let mut lane = self.route.lane.lock()?;
        if !routes.active(&self.route) || !lane.applied.is_some_and(|p| routes.delegates(p)) {
            lane.pending = None;
            return Ok(None);
        }
        Ok(lane.pending.as_mut().and_then(|p| p.request.take()))
    }
    pub fn answer(&self, bytes: &[u8]) -> Result<(), Error> {
        let (digest, response) = bytes
            .split_first_chunk::<32>()
            .ok_or(worth_store::Error::ReplicaRole)?;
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
            && route.active(&self.route)
        {
            route.connection = Weak::new();
        }
        drop(self.route.clear());
    }
}
impl Route {
    pub(super) fn clear(&self) -> Result<(), Error> {
        let mut lane = self.lane.lock()?;
        lane.pending = None;
        lane.applied = None;
        Ok(())
    }
    pub(crate) fn current(self: &Arc<Self>, core: &Core) -> bool {
        core.replica.lock().is_ok_and(|r| r.active(self))
            && self.site.authorize(core, self.principal).is_ok()
    }
    pub(crate) fn eligible(
        self: &Arc<Self>,
        core: &Core,
        fenced: &Fenced,
        point: ReplicaPoint,
    ) -> bool {
        self.current(core)
            && core.rel.shown_prefix(&fenced.view).ok().flatten() == Some(point.lsn())
            && core.replica.lock().is_ok_and(|routes| {
                routes.active(self)
                    && routes.delegates(point)
                    && self
                        .lane
                        .lock()
                        .is_ok_and(|lane| lane.applied == Some(point))
            })
    }

    pub(crate) fn request(
        self: &Arc<Self>,
        core: &Core,
        fenced: &Fenced,
        id: EntityId,
    ) -> Option<(ReplicaRow, i64, ReplicaPoint)> {
        let point = self.lane.lock().ok()?.applied?;
        if !self.eligible(core, fenced, point) {
            return None;
        }
        let audience = fenced.view.audience();
        let at = audience.at().unix_micros();
        let expiry = at.saturating_add(2_000_000);
        let (send, receive) = sync_channel(1);
        let sequence = {
            let lane = self.lane.lock().ok()?;
            if lane.pending.is_some() {
                return None;
            }
            lane.sequence.checked_add(1)?
        };
        let data = ReplicaGrant::encode(&fenced.view, point, self.connection, sequence, id, expiry)
            .ok()?;
        let digest = self.site.tag(b"single read", &self.channel, &data);
        {
            let routes = core.replica.lock().ok()?;
            let mut lane = self.lane.lock().ok()?;
            if !routes.active(self)
                || !routes.delegates(point)
                || lane.applied != Some(point)
                || lane.pending.is_some()
                || lane.sequence >= sequence
            {
                return None;
            }
            lane.sequence = sequence;
            lane.pending = Some(Pending {
                digest,
                request: Some([digest.as_slice(), &data].concat()),
                send,
            });
        }
        (self.wake)();
        let Ok(bytes) = receive.recv_timeout(Duration::from_millis(500)) else {
            let mut lane = self.lane.lock().ok()?;
            if lane.pending.as_ref().is_some_and(|p| p.digest == digest) {
                lane.pending = None;
            }
            return None;
        };
        let (tag, row) = bytes.split_first_chunk::<32>()?;
        if *tag != self.site.tag(b"disclosed response", &digest, row) {
            return None;
        }
        Some((
            decode_admitted(row, DecodeBudget::STORED).ok()?,
            expiry,
            point,
        ))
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
            .ok_or(worth_store::Error::ReplicaRole)?;
        let grant = self.inner.rel.admit(&self.site().key, request)?;
        let layout = self.inner.lowered.layout(grant.row().table())?;
        let row: ReplicaRow = grant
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
