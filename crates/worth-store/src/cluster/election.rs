use super::{epoch, refused, ClusterStore, Role};
use crate::{Error, LogCoord, MemberKey};
use std::sync::Arc;

/// A local loan. An outstanding Arc prevents reuse of its generation.
///
/// ```compile_fail
/// fn duplicate(g: worth_store::ClusterLeaderToken) { let _ = g.clone(); }
/// ```
/// ```compile_fail
/// let _ = worth_store::ClusterLeaderToken { term: 1, generation: std::sync::Arc::new(()) };
/// ```
pub struct ClusterLeaderToken {
    term: u64,
    generation: Arc<()>,
}
impl ClusterLeaderToken {
    pub fn term(&self) -> u64 {
        self.term
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RequestVote {
    pub(super) config: [u8; 32],
    pub(super) candidate: MemberKey,
    pub(super) term: u64,
    pub(super) last: LogCoord,
}
impl RequestVote {
    pub fn term(self) -> u64 {
        self.term
    }
    pub fn last(self) -> LogCoord {
        self.last
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Vote {
    pub(super) config: [u8; 32],
    pub(super) member: MemberKey,
    pub(super) term: u64,
    pub(super) candidate: MemberKey,
    pub(super) granted: bool,
}
impl Vote {
    pub fn granted(self) -> bool {
        self.granted
    }
}

impl ClusterStore {
    pub fn authorize(&self, token: &ClusterLeaderToken) -> Result<(), Error> {
        self.health.check()?;
        if matches!(&self.role, Role::Leader(g) if Arc::ptr_eq(g, &token.generation) && token.term == self.durable.term)
        {
            Ok(())
        } else {
            Err(Error::ForeignCommit)
        }
    }
    pub fn step_down(&mut self) {
        self.retain_extension();
        self.role = Role::Follower(None);
        self.pending = None;
        self.read = None;
    }
    pub(super) fn peer(
        &mut self,
        authenticated: MemberKey,
        sender: MemberKey,
        config: [u8; 32],
        term: u64,
    ) -> Result<(), Error> {
        self.health.check()?;
        let own = self.durable.config;
        if authenticated != sender
            || own.digest != config
            || sender == own.local
            || !own.genesis.members.contains(&sender)
        {
            return Err(refused("unauthenticated or foreign voter"));
        }
        self.checked(self.witness.check())?;
        if term > self.durable.term {
            self.step_down();
            self.checked(epoch(term))?;
            self.durable.term = term;
            self.durable.voted_for = None;
            self.persist()?;
        }
        Ok(())
    }
    pub fn campaign(&mut self) -> Result<RequestVote, Error> {
        self.health.check()?;
        let term = self.durable.term.checked_add(1).ok_or(Error::Exhausted)?;
        epoch(term)?;
        self.step_down();
        let candidate = self.durable.config.local;
        self.durable.term = term;
        self.durable.voted_for = Some(candidate);
        self.persist()?;
        self.role = Role::Candidate;
        Ok(RequestVote {
            term,
            candidate,
            config: self.durable.config.digest,
            last: self.last(),
        })
    }
    pub fn vote(&mut self, authenticated: MemberKey, request: RequestVote) -> Result<Vote, Error> {
        let RequestVote {
            config,
            candidate,
            term,
            last,
        } = request;
        self.peer(authenticated, candidate, config, term)?;
        let here = self.last();
        let fresh = (last.term, last.lsn) > (here.term, here.lsn) || last == here;
        let granted = term == self.durable.term
            && fresh
            && last.term < term
            && self
                .durable
                .voted_for
                .is_none_or(|prior| prior == candidate);
        if granted && self.durable.voted_for.is_none() {
            self.durable.voted_for = Some(candidate);
            self.persist()?;
        }
        Ok(Vote {
            config,
            member: self.durable.config.local,
            term: self.durable.term,
            candidate,
            granted,
        })
    }
    /// Exactly one authenticated non-self vote completes a durable self-vote.
    pub fn win(
        &mut self,
        authenticated: MemberKey,
        reply: Vote,
    ) -> Result<ClusterLeaderToken, Error> {
        self.peer(authenticated, reply.member, reply.config, reply.term)?;
        if !matches!(self.role, Role::Candidate)
            || !reply.granted
            || reply.term != self.durable.term
            || reply.candidate != self.durable.config.local
            || self.durable.voted_for != Some(reply.candidate)
        {
            return Err(Error::ForeignCommit);
        }
        let generation = Arc::new(());
        self.archive_verified.clear();
        self.role = Role::Leader(generation.clone());
        Ok(ClusterLeaderToken {
            term: reply.term,
            generation,
        })
    }
}
