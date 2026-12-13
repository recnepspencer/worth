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

/// A prospective ballot. The open generation and request number distinguish
/// retries with identical logs and terms, including after recovery.
#[derive(Clone, Copy, Debug)]
pub struct PreVoteRequest {
    config: [u8; 32],
    candidate: MemberKey,
    next_term: u64,
    last: LogCoord,
    generation: u32,
    id: u64,
}
impl PreVoteRequest {
    pub fn next_term(self) -> u64 {
        self.next_term
    }
    pub fn last(self) -> LogCoord {
        self.last
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PreVote {
    request: PreVoteRequest,
    member: MemberKey,
    term: u64,
    granted: bool,
}
impl PreVote {
    /// The respondent's durable term, including on a denial.
    pub fn term(self) -> u64 {
        self.term
    }
    pub fn granted(self) -> bool {
        self.granted
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RequestVote {
    config: [u8; 32],
    candidate: MemberKey,
    term: u64,
    last: LogCoord,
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
    config: [u8; 32],
    member: MemberKey,
    term: u64,
    candidate: MemberKey,
    granted: bool,
}
impl Vote {
    pub fn granted(self) -> bool {
        self.granted
    }
}

impl ClusterStore {
    pub(super) fn authorize(&self, token: &ClusterLeaderToken) -> Result<(), Error> {
        self.health.check()?;
        if matches!(&self.role, Role::Leader(g) if Arc::ptr_eq(g, &token.generation) && token.term == self.durable.term)
        {
            Ok(())
        } else {
            Err(Error::ForeignCommit)
        }
    }
    /// The driver signals expiry of the election window here. Each
    /// authenticated current-term append renews that window, including
    /// heartbeats. Until expiry both the leader and its followers refuse
    /// probes. Expiry also cancels outstanding local election rounds.
    pub fn step_down(&mut self) {
        self.probe = None;
        self.archive_verified = false;
        self.role = Role::Follower(None);
        self.pending = None;
        self.read = None;
    }
    fn authenticate(
        &self,
        authenticated: MemberKey,
        sender: MemberKey,
        config: [u8; 32],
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
        self.checked(self.witness.verify())
    }
    pub(super) fn peer(
        &mut self,
        authenticated: MemberKey,
        sender: MemberKey,
        config: [u8; 32],
        term: u64,
    ) -> Result<(), Error> {
        self.authenticate(authenticated, sender, config)?;
        if term > self.durable.term {
            self.step_down();
            self.checked(epoch(term))?;
            self.durable.term = term;
            self.durable.voted_for = None;
            self.persist()?;
        }
        Ok(())
    }
    fn leader_active(&self) -> bool {
        matches!(self.role, Role::Follower(Some(_)) | Role::Leader(_))
    }

    fn fresh(&self, last: LogCoord, term: u64) -> bool {
        let here = self.durable.last;
        last.term < term && ((last.term, last.lsn) > (here.term, here.lsn) || last == here)
    }

    /// Issue a new probe, superseding any earlier one. No durable self-vote.
    pub fn begin_pre_vote(&mut self) -> Result<PreVoteRequest, Error> {
        self.health.check()?;
        self.checked(self.witness.verify())?;
        if self.leader_active() {
            return Err(Error::ForeignCommit);
        }
        let next_term = self.durable.term.checked_add(1).ok_or(Error::Exhausted)?;
        epoch(next_term)?;
        let id = self.request_id()?;
        self.probe = Some(id);
        Ok(PreVoteRequest {
            config: self.durable.config.digest,
            candidate: self.durable.config.local,
            next_term,
            last: self.durable.last,
            generation: self.durable.lease_epoch,
            id,
        })
    }

    /// A prospective term is never evidence of a higher durable term.
    pub fn pre_vote(
        &self,
        authenticated: MemberKey,
        request: PreVoteRequest,
    ) -> Result<PreVote, Error> {
        self.authenticate(authenticated, request.candidate, request.config)?;
        Ok(PreVote {
            request,
            member: self.durable.config.local,
            term: self.durable.term,
            granted: !self.leader_active()
                && request.next_term > self.durable.term
                && self.fresh(request.last, request.next_term),
        })
    }

    /// Process every reply, including denials. A higher durable term cancels
    /// the probe, allowing a retry from that term. Only a grant from a
    /// distinct authenticated peer completes the fixed majority.
    pub fn campaign(
        &mut self,
        authenticated: MemberKey,
        reply: PreVote,
    ) -> Result<RequestVote, Error> {
        let r = reply.request;
        if r.candidate != self.durable.config.local {
            return Err(Error::ForeignCommit);
        }
        self.peer(authenticated, reply.member, r.config, reply.term)?;
        let term = r.next_term;
        if !reply.granted
            || self.leader_active()
            || r.generation != self.durable.lease_epoch
            || self.probe != Some(r.id)
            || self.durable.term.checked_add(1) != Some(term)
            || self.durable.last != r.last
        {
            return Err(Error::ForeignCommit);
        }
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
            last: self.durable.last,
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
        let granted = term == self.durable.term
            && self.fresh(last, term)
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
        self.archive_verified = false;
        self.role = Role::Leader(generation.clone());
        Ok(ClusterLeaderToken {
            term: reply.term,
            generation,
        })
    }
}
