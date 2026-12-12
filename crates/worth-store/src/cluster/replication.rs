use super::{log, ClusterLeaderToken, ClusterStore, Role};
use crate::{BlobId, Error, LogCoord, MemberKey};
use std::sync::Arc;

/// One bounded request, created only by an elected voter. An authenticated
/// transport must preserve the sender binding. A retry can reuse the bytes.
#[derive(Clone, Debug)]
pub struct AppendRequest {
    pub(super) config: [u8; 32],
    pub(super) leader: MemberKey,
    pub(super) term: u64,
    pub(super) id: u64,
    pub(super) prev: LogCoord,
    pub(super) entry: Option<Arc<[u8]>>,
    pub(super) committed: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct DurableMatch {
    pub(super) config: [u8; 32],
    pub(super) member: MemberKey,
    pub(super) leader: MemberKey,
    pub(super) term: u64,
    pub(super) id: u64,
    pub(super) point: LogCoord,
}
impl DurableMatch {
    pub fn point(self) -> LogCoord {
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
    pub(super) fn check_floor(&self, floor: u64) -> Result<(), Error> {
        // Includes the ten-second future reservation. No single voter
        // can advance group time beyond this bound on an honest peer.
        const MAX_AHEAD: u64 = 300_000_000;
        let now = (self.config.voter_wall)().ok_or(Error::ClockAhead)?;
        if floor > now.saturating_add(MAX_AHEAD) {
            return Err(Error::ClockAhead);
        }
        Ok(())
    }

    fn request_id(&mut self) -> Result<u64, Error> {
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
        let prev = self.last();
        if self.pending.is_some()
            || barrier != (prev.term < token.term())
            || (!barrier && self.durable.committed != prev)
            || floor < self.durable.authority_floor
            || (prev.lsn > self.durable.snapshot_boundary.lsn
                && floor < log::decode(&self.frame(prev.lsn)?)?.floor)
        {
            return Err(Error::ForeignCommit);
        }
        self.check_floor(floor)?;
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
    ) -> Result<DurableMatch, Error> {
        let r = request;
        self.peer(authenticated, r.leader, r.config, r.term)?;
        if r.term != self.durable.term
            || matches!(self.role, Role::Leader(_))
            || matches!(self.role, Role::Follower(Some(key)) if key != r.leader)
        {
            return Err(Error::ForeignCommit);
        }
        self.role = Role::Follower(Some(r.leader));
        if self.coord(r.prev.lsn)? != r.prev {
            return Err(Error::ArchiveDiverged);
        }
        if r.prev.lsn > self.durable.snapshot_boundary.lsn {
            // A cached coordinate cannot acknowledge a damaged WAL frame.
            self.checked(self.frame(r.prev.lsn))?;
        }
        let point = if let Some(entry) = &r.entry {
            self.check_floor(log::decode(entry)?.floor)?;
            self.store_entry(r.prev, entry)?
        } else {
            r.prev
        };
        let through = r.committed.min(point.lsn);
        if through > self.durable.committed.lsn {
            self.advance(self.coord(through)?)?;
        }
        self.health.check()?;
        if r.term != self.durable.term || self.storage.wal.synced_through() < point.lsn {
            return Err(Error::ForeignCommit);
        }
        Ok(DurableMatch {
            member: self.durable.config.local,
            leader: r.leader,
            term: r.term,
            config: r.config,
            id: r.id,
            point,
        })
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
    pub(super) fn confirm(
        &mut self,
        token: &ClusterLeaderToken,
        authenticated: MemberKey,
        ack: DurableMatch,
        expected: Option<(u64, LogCoord)>,
    ) -> Result<(), Error> {
        self.peer(authenticated, ack.member, ack.config, ack.term)?;
        self.authorize(token)?;
        if ack.term != token.term()
            || ack.leader != self.durable.config.local
            || expected != Some((ack.id, ack.point))
            || self.coord(ack.point.lsn)? != ack.point
            || self.storage.wal.synced_through() < ack.point.lsn
        {
            return Err(Error::ForeignCommit);
        }
        Ok(())
    }
    pub fn commit(
        &mut self,
        token: &ClusterLeaderToken,
        authenticated: MemberKey,
        ack: DurableMatch,
    ) -> Result<QuorumCommitted, Error> {
        self.confirm(token, authenticated, ack, self.pending)?;
        if ack.point.term != token.term() || ack.point.lsn <= self.durable.committed.lsn {
            return Err(Error::ForeignCommit);
        }
        self.advance(ack.point)?;
        self.pending = None;
        // A fresh response still proves this term at its original committed
        // prefix. Only consumption, a newer round or step-down invalidates it.
        Ok(QuorumCommitted {
            point: ack.point,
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
        ack: DurableMatch,
    ) -> Result<ReadIndex, Error> {
        self.confirm(token, authenticated, ack, self.read)?;
        self.read = None;
        Ok(ReadIndex {
            term: ack.term,
            id: ack.id,
            point: ack.point,
        })
    }
}
