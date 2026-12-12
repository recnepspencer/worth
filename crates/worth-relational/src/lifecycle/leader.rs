//! One Home incarnation per elected generation. Outstanding passes can
//! never inherit a successor's token, even after re-election on this node.
use super::Admission;
use crate::Error;
use std::sync::{Arc, Mutex};
use worth_store::{BlobId, ClusterLeaderToken, LogCoord, QuorumCommitted, Voter};

pub(crate) struct LeaderAdmission {
    voter: Arc<Voter>,
    token: ClusterLeaderToken,
    pub(crate) slot: Mutex<()>,
    reads: Mutex<()>,
}
impl LeaderAdmission {
    pub(crate) fn new(voter: Arc<Voter>, token: ClusterLeaderToken) -> Self {
        Self {
            voter,
            token,
            slot: Mutex::new(()),
            reads: Mutex::new(()),
        }
    }
    pub(crate) fn term(&self) -> u64 {
        self.token.term()
    }
    pub(crate) fn check(&self) -> Result<(), Error> {
        self.voter
            .authorize(&self.token)
            .map_err(|_| Error::HomeClosed)
    }
    pub(crate) fn point(&self) -> Result<LogCoord, Error> {
        self.check()?;
        Ok(self.voter.status()?.committed)
    }
    pub(crate) fn read(&self) -> Result<u64, Error> {
        let _round = self.reads.lock().map_err(|_| Error::Poisoned)?;
        self.voter
            .read(&self.token)
            .map(|i| i.point().lsn)
            .map_err(|_| Error::HomeClosed)
    }
    pub(crate) fn ceiling(&self) -> Result<u64, Error> {
        Ok(self.voter.status()?.authority_floor)
    }
    pub(crate) fn append(
        &self,
        prev: LogCoord,
        floor: u64,
        bytes: &[u8],
        objects: &[BlobId],
    ) -> Result<QuorumCommitted, Error> {
        self.check()?;
        self.voter
            .propose(&self.token, prev, floor, bytes, objects)
            .map_err(|e| {
                if e == worth_store::Error::ForeignCommit {
                    Error::HomeClosed
                } else {
                    e.into()
                }
            })
    }
    pub(crate) fn storage(&self) -> (&Voter, &ClusterLeaderToken) {
        (&self.voter, &self.token)
    }
    pub(crate) fn synchronize(&self) -> Result<(), Error> {
        Ok(self.voter.synchronize(&self.token)?)
    }
    pub(crate) fn resign(&self) -> Result<(), Error> {
        Ok(self.voter.resign(&self.token)?)
    }
}
impl Admission {
    pub(crate) fn check_clock(&self, wall: i64) -> Result<(), Error> {
        if let Some(leader) = self.leader.get() {
            leader.check()?;
            if u64::try_from(wall).map_err(|_| Error::HomeClosed)? > leader.ceiling()? {
                return Err(Error::HomeClosed);
            }
        }
        Ok(())
    }
}
