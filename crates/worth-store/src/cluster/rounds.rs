//! The managed driver exchanges owned packets. Only ClusterStore counts
//! votes, verifies prefix matches and mints witnesses. No peer wait holds
//! its mutex. A failed proposal surrenders the role to force recovery.
use super::{
    log,
    wire::{Reply, Request},
    ClusterLeaderToken, ClusterStatus, ClusterStore, QuorumCommitted, ReadIndex,
};
use crate::{BlobId, Error, LogCoord, MemberKey, RecoveredRecord, RecoveryReader, Store};
use std::sync::{Arc, Mutex, MutexGuard};
use worth_id::{CommitSeq, RecoveryEpoch, Stamp};

mod peers;
use peers::{wait, Pair, Peer};

type Exchange = dyn Fn(MemberKey, &[u8]) -> Option<Vec<u8>> + Send + Sync;

pub struct Voter {
    state: Mutex<ClusterStore>,
    peers: [MemberKey; 2],
    config: [u8; 32],
    exchange: Arc<Exchange>,
    replication: Pair,
    reads: Pair,
}

impl Voter {
    pub const MAX_PACKET: usize = super::wire::LIMIT;
    pub fn new(store: ClusterStore, exchange: Arc<Exchange>) -> Result<Self, Error> {
        let config = store.durable.config;
        let mut others = config
            .genesis
            .members
            .into_iter()
            .filter(|k| *k != config.local);
        let peers = [
            others.next().ok_or(Error::ForeignCommit)?,
            others.next().ok_or(Error::ForeignCommit)?,
        ];
        Ok(Self {
            state: Mutex::new(store),
            peers,
            config: config.digest,
            replication: Pair::open(peers, &exchange)?,
            reads: Pair::open(peers, &exchange)?,
            exchange,
        })
    }
    pub(super) fn lock(&self) -> Result<MutexGuard<'_, ClusterStore>, Error> {
        self.state.lock().map_err(|_| Error::ForeignCommit)
    }
    pub fn status(&self) -> Result<ClusterStatus, Error> {
        self.lock()?.status()
    }
    pub fn authorize(&self, t: &ClusterLeaderToken) -> Result<(), Error> {
        self.lock()?.authorize(t)
    }
    pub fn resign(&self, t: &ClusterLeaderToken) -> Result<(), Error> {
        let mut s = self.lock()?;
        s.authorize(t)?;
        s.step_down();
        Ok(())
    }
    pub fn handoff(&self, term: u64) -> Result<bool, Error> {
        let point = self.status()?.last_durable;
        for peer in self.peers {
            if let Ok(Reply::Elected(next, matched)) =
                wait(self.call(Peer::direct(peer), Request::Handoff(term, point)))
                && next > term
                && matched == point
                && self.status()?.term <= next
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// The transport authenticates both directions and associates a
    /// single response with this request. No routing hint is a match.
    async fn call(&self, peer: Peer<'_>, request: Request) -> Result<Reply, Error> {
        let bytes = request.encode(self.config);
        let raw = match peer.lane {
            Some(lane) => lane.exchange(bytes).await,
            None => (self.exchange)(peer.key, &bytes),
        }
        .ok_or(Error::OutsideCoverage)?;
        let peer = peer.key;
        let reply = Reply::decode(peer, self.config, &raw)?;
        if matches!(reply, Reply::ClockAhead) {
            return Err(Error::ClockAhead);
        }
        if let Reply::Reject(term, _) = reply {
            self.lock()?.peer(peer, peer, self.config, term)?;
        }
        Ok(reply)
    }
    pub fn receive(
        &self,
        peer: MemberKey,
        bytes: &[u8],
        campaign: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, Error> {
        if !self.peers.contains(&peer) {
            return Err(Error::ForeignCommit);
        }
        let request = Request::decode(peer, self.config, bytes)?;
        let mut s = self.lock()?;
        let reply = match request {
            Request::Clock(term, floor) => {
                if term < s.durable.term {
                    Reply::Reject(s.durable.term, s.last().lsn)
                } else if s.check_floor(floor).is_err() {
                    Reply::ClockAhead
                } else {
                    Reply::Clock(term, floor)
                }
            }
            Request::Vote(v) => Reply::Vote(s.vote(peer, v)?),
            Request::Append(a) => match s.append(peer, &a) {
                Ok(m) => Reply::Match(m),
                Err(Error::ClockAhead) => Reply::ClockAhead,
                Err(Error::OutsideCoverage | Error::ArchiveDiverged | Error::ForeignCommit) => {
                    let status = s.status()?;
                    Reply::Reject(status.term, status.last_durable.lsn)
                }
                Err(e) => return Err(e),
            },
            Request::Object(id, data) => {
                if s.stage(&data)? != id {
                    return Err(Error::ArchiveDiverged);
                }
                Reply::Done
            }
            Request::Snapshot(d) => {
                if !matches!(s.role,super::Role::Follower(Some(id)) if id==peer) {
                    return Err(Error::ForeignCommit);
                }
                s.install(peer, d)?;
                Reply::Done
            }
            Request::Handoff(term, point) => {
                if term != s.durable.term
                    || s.last() != point
                    || !matches!(s.role,super::Role::Follower(Some(id)) if id==peer)
                {
                    return Err(Error::ForeignCommit);
                }
                drop(s);
                if !campaign() {
                    return Err(Error::ForeignCommit);
                }
                let elected = self.lock()?;
                let status = elected.status()?;
                if !status.leader
                    || status.term <= term
                    || status.committed.term != status.term
                    || elected.coord(point.lsn)? != point
                {
                    return Err(Error::ForeignCommit);
                }
                Reply::Elected(status.term, point)
            }
        };
        Ok(reply.encode(self.config))
    }
    pub fn elect(&self) -> Result<ClusterLeaderToken, Error> {
        let vote = self.lock()?.campaign()?;
        self.replication.first(async |peer| {
            let Reply::Vote(reply) = self.call(peer, Request::Vote(vote)).await? else {
                return Err(Error::ForeignCommit);
            };
            self.lock()?.win(peer.key, reply)
        })
    }
    async fn object(&self, peer: Peer<'_>, id: BlobId) -> Result<(), Error> {
        let bytes = self.lock()?.object(id)?;
        if !matches!(
            self.call(peer, Request::Object(id, bytes)).await?,
            Reply::Done
        ) {
            return Err(Error::ForeignCommit);
        }
        Ok(())
    }
    // Backtrack on mismatches, then advance strictly. Never keep a queue
    // of frames for a stalled peer. A second mismatch during repair aborts.
    async fn catch_up(
        &self,
        t: &ClusterLeaderToken,
        peer: Peer<'_>,
        target: u64,
    ) -> Result<super::DurableMatch, Error> {
        let mut after = target.checked_sub(1).ok_or(Error::OutsideCoverage)?;
        let mut advancing = false;
        loop {
            let snapshot = self.lock()?.installed()?;
            if let Some(d) = snapshot
                && after < d.point().lsn
            {
                self.object(peer, d.image()).await?;
                if !matches!(self.call(peer, Request::Snapshot(d)).await?, Reply::Done) {
                    return Err(Error::ForeignCommit);
                }
                after = d.point().lsn;
                advancing = true;
                if after == target {
                    let heartbeat = self.lock()?.heartbeat(t, target)?;
                    if let Reply::Match(m) = self.call(peer, Request::Append(heartbeat)).await? {
                        return Ok(m);
                    }
                    return Err(Error::OutsideCoverage);
                }
            }
            let packet = self.lock()?.replicate(t, after)?;
            if let Some(entry) = &packet.entry {
                for id in log::decode(entry)?.dependencies.as_chunks::<32>().0 {
                    self.object(peer, BlobId::from_bytes(*id)).await?;
                }
            }
            match self.call(peer, Request::Append(packet)).await? {
                Reply::Match(m) if m.point().lsn == after + 1 => {
                    after += 1;
                    if after == target {
                        return Ok(m);
                    }
                    advancing = true;
                }
                Reply::Reject(_, last) if !advancing && after > 0 => after = (after - 1).min(last),
                Reply::Vote(_)
                | Reply::Match(_)
                | Reply::Reject(..)
                | Reply::Done
                | Reply::Clock(..)
                | Reply::ClockAhead
                | Reply::Elected(..) => return Err(Error::OutsideCoverage),
            }
        }
    }
    pub fn read(&self, t: &ClusterLeaderToken) -> Result<ReadIndex, Error> {
        let packet = self.lock()?.begin_read(t)?;
        self.reads.first(async |peer| {
            let mut reply = self.call(peer, Request::Append(packet.clone())).await?;
            if matches!(reply, Reply::Reject(..)) {
                self.catch_up(t, peer, packet.prev.lsn).await?;
                reply = self.call(peer, Request::Append(packet.clone())).await?;
            }
            let Reply::Match(m) = reply else {
                return Err(Error::ForeignCommit);
            };
            self.lock()?.read_index(t, peer.key, m)
        })
    }
    pub fn inherited_floor(&self, t: &ClusterLeaderToken) -> Result<u64, Error> {
        let s = self.lock()?;
        s.authorize(t)?;
        if s.last() == s.durable.snapshot_boundary {
            return Ok(s.durable.snapshot_floor);
        }
        Ok(log::decode(&s.frame(s.last().lsn)?)?.floor)
    }
    pub fn propose(
        &self,
        t: &ClusterLeaderToken,
        predecessor: LogCoord,
        floor: u64,
        delta: &[u8],
        objects: &[BlobId],
    ) -> Result<QuorumCommitted, Error> {
        // Check new reservations before appending a potentially unreplicable
        // suffix. This is advisory only: append checks the receiving clock
        // again before any durable match can be returned.
        if floor > self.inherited_floor(t)? {
            self.replication.first(async |peer| {
                let reply = self.call(peer, Request::Clock(t.term(), floor)).await?;
                if matches!(reply, Reply::Clock(term, checked) if term == t.term() && checked == floor) {
                    Ok(())
                } else {
                    Err(Error::ForeignCommit)
                }
            })?;
        }
        let point = {
            let mut s = self.lock()?;
            s.authorize(t)?;
            if s.last() != predecessor {
                return Err(Error::ForeignCommit);
            }
            let bytes = worth_id::usize_to_u64(
                log::ENVELOPE_BYTES
                    .saturating_add(objects.len().saturating_mul(32))
                    .saturating_add(delta.len()),
            );
            let limit = worth_id::usize_to_u64(super::wire::ENTRY_BYTES);
            if bytes > limit {
                return Err(Error::TooLarge { bytes, limit });
            }
            for id in objects {
                let bytes = s.storage.blobs.reader(*id)?.len();
                let limit = worth_id::usize_to_u64(super::wire::OBJECT_BYTES);
                if bytes > limit {
                    return Err(Error::TooLarge { bytes, limit });
                }
            }
            if predecessor.term < t.term() {
                s.barrier(t, floor, delta, objects)?
            } else {
                s.publish(t, floor, delta, objects)?
            }
        };
        let matched = self.replication.first(async |peer| {
            let ack = self.catch_up(t, peer, point.lsn).await?;
            if ack.point() != point {
                return Err(Error::ForeignCommit);
            }
            // A delayed or replayed reply at this coordinate must not
            // cancel the other peer's valid match for this request.
            let mut state = self.lock()?;
            let pending = state.pending;
            state.confirm(t, peer.key, ack, pending)?;
            Ok((peer.key, ack))
        });
        let (peer, ack) = match matched {
            Ok(m) => m,
            Err(e) => {
                self.resign(t)?;
                return Err(e);
            }
        };
        self.lock()?.commit(t, peer, ack)
    }
    /// Operator-driven bounded-memory repair, independent of the fast quorum.
    pub fn synchronize(&self, t: &ClusterLeaderToken) -> Result<(), Error> {
        wait(self.repair(t))
    }
    async fn repair(&self, t: &ClusterLeaderToken) -> Result<(), Error> {
        let target = self.status()?.committed.lsn;
        for peer in self.peers {
            let peer = Peer::direct(peer);
            let packet = self.lock()?.heartbeat(t, target)?;
            let mut reply = self.call(peer, Request::Append(packet.clone())).await;
            if matches!(reply, Ok(Reply::Reject(..))) {
                self.catch_up(t, peer, target).await?;
                reply = self.call(peer, Request::Append(packet)).await;
            }
            // An already caught-up follower also needs to retire its own
            // segments. Installation still requires its local archive proof.
            let image = self.lock()?.installed()?;
            if matches!(reply, Ok(Reply::Match(m)) if m.point().lsn==target)
                && let Some(d) = image
                && d.point().lsn == target
            {
                self.object(peer, d.image()).await?;
                if !matches!(self.call(peer, Request::Snapshot(d)).await?, Reply::Done) {
                    return Err(Error::OutsideCoverage);
                }
            }
        }
        self.authorize(t)
    }
    pub fn recovery(&self, t: &ClusterLeaderToken) -> Result<(Arc<Store>, RecoveryReader), Error> {
        let s = self.lock()?;
        s.authorize(t)?;
        let reader = RecoveryReader::new(&s.manifest()?, &s.storage.pages, &s.storage.blobs);
        Ok((s.storage.clone(), reader))
    }
    pub fn record(&self, t: &ClusterLeaderToken, lsn: u64) -> Result<RecoveredRecord, Error> {
        let s = self.lock()?;
        s.authorize(t)?;
        let entry = s.committed_entry(lsn)?;
        let stamp = Stamp::new(
            RecoveryEpoch::new(super::epoch(entry.point.term)?),
            CommitSeq::new(lsn),
        );
        Ok(RecoveredRecord {
            lsn: crate::Lsn::new(lsn),
            stamp,
            payload: entry.payload,
        })
    }
}
