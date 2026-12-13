use super::{log, ClusterLeaderToken, ClusterStore, Role};
use crate::{BlobId, Error, LogCoord, MemberKey};
use std::sync::Arc;

/// One bounded request, created only by an elected voter. An authenticated
/// transport must preserve the sender binding. A retry can reuse the bytes.
#[derive(Clone, Debug)]
pub struct AppendRequest {
    config: [u8; 32],
    leader: MemberKey,
    term: u64,
    id: u64,
    prev: LogCoord,
    entry: Option<Arc<[u8]>>,
    committed: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct AppendReply {
    config: [u8; 32],
    member: MemberKey,
    leader: MemberKey,
    term: u64,
    id: u64,
    point: Option<LogCoord>,
}
impl AppendReply {
    pub fn term(self) -> u64 {
        self.term
    }
    /// A stale leader receives the durable term without a match.
    pub fn point(self) -> Option<LogCoord> {
        self.point
    }
}

/// Exact, single-consumer authority. A local full sync cannot mint it.
/// ```compile_fail
/// fn duplicate(q: worth_store::QuorumCommitted) { let _ = q.clone(); }
/// ```
/// ```compile_fail
/// fn forge(point: worth_store::LogCoord) { let _ = worth_store::QuorumCommitted { point, config: [0; 32] }; }
/// ```
#[derive(Debug)]
pub struct QuorumCommitted {
    point: LogCoord,
    config: [u8; 32],
}
impl QuorumCommitted {
    pub fn point(&self) -> LogCoord {
        self.point
    }
    pub fn config_digest(&self) -> [u8; 32] {
        self.config
    }
}

pub struct ReadIndex {
    term: u64,
    id: u64,
    point: LogCoord,
}
impl ReadIndex {
    pub fn point(&self) -> LogCoord {
        self.point
    }
    pub fn request_id(&self) -> u64 {
        self.id
    }
    pub fn term(&self) -> u64 {
        self.term
    }
}

impl ClusterStore {
    pub(super) fn request_id(&mut self) -> Result<u64, Error> {
        self.serial = self.serial.checked_add(1).ok_or(Error::Exhausted)?;
        Ok(self.serial)
    }
    /// The caller supplies the canonical incarnation delta. It must carry
    /// forward any higher clock reservation in the inherited suffix.
    pub fn barrier(
        &mut self,
        token: &ClusterLeaderToken,
        floor: u64,
        delta: &[u8],
        objects: &[BlobId],
    ) -> Result<LogCoord, Error> {
        self.propose(token, true, floor, delta, objects)
    }
    pub fn publish(
        &mut self,
        token: &ClusterLeaderToken,
        floor: u64,
        delta: &[u8],
        objects: &[BlobId],
    ) -> Result<LogCoord, Error> {
        self.propose(token, false, floor, delta, objects)
    }
    fn propose(
        &mut self,
        token: &ClusterLeaderToken,
        barrier: bool,
        floor: u64,
        delta: &[u8],
        objects: &[BlobId],
    ) -> Result<LogCoord, Error> {
        self.authorize(token)?;
        let prev = self.durable.last;
        if self.pending.is_some()
            || barrier != (prev.term < token.term())
            || (!barrier && self.durable.committed != prev)
            || floor < self.durable.authority_floor
            || (prev.lsn > self.durable.snapshot_boundary.lsn
                && floor < log::decode(&self.frame(prev.lsn)?)?.floor)
        {
            return Err(Error::ForeignCommit);
        }
        let id = self.request_id()?;
        let bytes = log::encode(
            self.durable.config,
            token.term(),
            floor,
            barrier,
            objects,
            delta,
        )?;
        let point = self.store_entry(prev, &bytes)?;
        self.pending = Some((id, point));
        Ok(point)
    }

    fn packet(&self, prev: LogCoord, id: u64, entry: Option<Arc<[u8]>>) -> AppendRequest {
        AppendRequest {
            config: self.durable.config.digest,
            leader: self.durable.config.local,
            term: self.durable.term,
            id,
            prev,
            entry,
            committed: self.durable.committed.lsn,
        }
    }
    /// Send exactly the next entry after a follower's probe. Sending
    /// inherited entries does not give them a proposal identifier.
    pub fn replicate(
        &mut self,
        token: &ClusterLeaderToken,
        after: u64,
    ) -> Result<AppendRequest, Error> {
        self.authorize(token)?;
        let prev = self.coord(after)?;
        let next = after.checked_add(1).ok_or(Error::Exhausted)?;
        let entry = self.frame(next)?;
        let id = match self.pending {
            Some((id, p)) if p.lsn == next => id,
            _ => self.request_id()?,
        };
        Ok(self.packet(prev, id, Some(entry.into())))
    }
    pub fn heartbeat(
        &mut self,
        token: &ClusterLeaderToken,
        through: u64,
    ) -> Result<AppendRequest, Error> {
        self.authorize(token)?;
        let prev = self.coord(through)?;
        let id = self.request_id()?;
        Ok(self.packet(prev, id, None))
    }

    pub fn append(
        &mut self,
        authenticated: MemberKey,
        request: &AppendRequest,
    ) -> Result<AppendReply, Error> {
        let r = request;
        self.peer(authenticated, r.leader, r.config, r.term)?;
        let mut reply = AppendReply {
            member: self.durable.config.local,
            leader: r.leader,
            term: self.durable.term,
            config: r.config,
            id: r.id,
            point: None,
        };
        if r.term < self.durable.term {
            return Ok(reply);
        }
        if matches!(self.role, Role::Leader(_))
            || matches!(self.role, Role::Follower(Some(key)) if key != r.leader)
        {
            return Err(Error::ForeignCommit);
        }
        self.probe = None;
        self.role = Role::Follower(Some(r.leader));
        if self.coord(r.prev.lsn)? != r.prev {
            return Err(Error::ArchiveDiverged);
        }
        if r.prev.lsn > self.durable.snapshot_boundary.lsn {
            // A cached coordinate cannot acknowledge a damaged WAL frame.
            self.checked(self.frame(r.prev.lsn))?;
        }
        let point = if let Some(entry) = &r.entry {
            self.store_entry(r.prev, entry)?
        } else {
            r.prev
        };
        let through = r.committed.min(point.lsn);
        if through > self.durable.committed.lsn {
            self.advance(self.coord(through)?)?;
        }
        self.health.check()?;
        if r.term != self.durable.term || self.wal.synced_through() < point.lsn {
            return Err(Error::ForeignCommit);
        }
        reply.point = Some(point);
        Ok(reply)
    }

    /// Process heartbeat and catch-up replies even without a pending commit
    /// or read. A refusal can revoke the local leader generation.
    pub fn observe_append(
        &mut self,
        authenticated: MemberKey,
        reply: AppendReply,
    ) -> Result<(), Error> {
        if reply.leader != self.durable.config.local {
            return Err(Error::ForeignCommit);
        }
        self.peer(authenticated, reply.member, reply.config, reply.term)
    }
    fn advance(&mut self, point: LogCoord) -> Result<(), Error> {
        let floor = log::decode(&self.frame(point.lsn)?)?.floor;
        if floor < self.durable.authority_floor {
            return Err(Error::ArchiveDiverged);
        }
        self.durable.committed = point;
        self.durable.authority_floor = floor;
        self.persist()
    }
    fn confirm(
        &mut self,
        token: &ClusterLeaderToken,
        authenticated: MemberKey,
        ack: AppendReply,
        expected: Option<(u64, LogCoord)>,
    ) -> Result<LogCoord, Error> {
        self.observe_append(authenticated, ack)?;
        self.authorize(token)?;
        let point = ack.point.ok_or(Error::ForeignCommit)?;
        if ack.term != token.term()
            || expected != Some((ack.id, point))
            || self.coord(point.lsn)? != point
            || self.wal.synced_through() < point.lsn
        {
            return Err(Error::ForeignCommit);
        }
        Ok(point)
    }
    pub fn commit(
        &mut self,
        token: &ClusterLeaderToken,
        authenticated: MemberKey,
        ack: AppendReply,
    ) -> Result<QuorumCommitted, Error> {
        let point = self.confirm(token, authenticated, ack, self.pending)?;
        if point.term != token.term() || point.lsn <= self.durable.committed.lsn {
            return Err(Error::ForeignCommit);
        }
        self.advance(point)?;
        self.pending = None;
        self.read = None;
        Ok(QuorumCommitted {
            point,
            config: ack.config,
        })
    }
    /// Each new round supersedes the previous one. A normal heartbeat
    /// response never shares its identifier.
    pub fn begin_read(&mut self, token: &ClusterLeaderToken) -> Result<AppendRequest, Error> {
        self.authorize(token)?;
        let point = self.durable.committed;
        if point.term != token.term() {
            return Err(Error::ForeignCommit);
        }
        let id = self.request_id()?;
        self.read = Some((id, point));
        Ok(self.packet(point, id, None))
    }
    pub fn read_index(
        &mut self,
        token: &ClusterLeaderToken,
        authenticated: MemberKey,
        ack: AppendReply,
    ) -> Result<ReadIndex, Error> {
        let point = self.confirm(token, authenticated, ack, self.read)?;
        self.read = None;
        Ok(ReadIndex {
            term: ack.term,
            id: ack.id,
            point,
        })
    }
}
