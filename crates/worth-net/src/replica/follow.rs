use super::{
    challenge, handshake, reseed_code, reseed_reason, Digest, Sealed, ACK, ANSWER, CHUNK, CREDIT,
    DATA, HELLO, PING, READ, RESEED, RESUME, WELCOME,
};
use crate::Error;
use worth_query_host::ReadReplica;

pub(crate) struct Follower<P> {
    pub session: super::Session,
    pub replica: ReadReplica<P>,
    nonce: Digest,
    sealed: Option<Sealed>,
    handle: u64,
    staged: Vec<u8>,
    inbox: worth_query_host::ReplicaInbox,
    pub executed: u64,
}
impl<P> Follower<P> {
    pub fn new(
        replica: &ReadReplica<P>,
        session: super::Session,
    ) -> Result<(Self, Vec<u8>), Error> {
        let nonce = replica.challenge()?;
        let hello = handshake(HELLO, &replica.channel(), &nonce)?;
        Ok((
            Self {
                session,
                replica: replica.clone(),
                nonce,
                sealed: None,
                handle: 1,
                staged: Vec::new(),
                inbox: Default::default(),
                executed: 0,
            },
            hello,
        ))
    }
    pub(crate) fn receive(&mut self, bytes: &[u8], cert: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        let site = self.replica.site();
        if !site.matches_source(cert) {
            return Err(Error::Unauthorized);
        }
        let Some(sealed) = &mut self.sealed else {
            let channel = self.replica.channel();
            let server = challenge(bytes, WELCOME, &channel)?;
            let mut sealed = Sealed::new(site, channel, self.nonce, server, false)?;
            self.replica.connected(self.nonce, server)?;
            let packet = match self.replica.status()?.reseed {
                Some(reason @ worth_query_host::ReseedReason::Diverged) => {
                    self.session
                        .registration
                        .issue(super::ReplicaIssue::Diverged);
                    sealed.control(RESEED, &reseed_code(reason))?
                }
                _ => sealed.control(RESUME, &self.replica.resume()?)?,
            };
            self.session.connected(sealed.id);
            self.sealed = Some(sealed);
            return Ok(Some(packet));
        };
        if !self.replica.follows(sealed.id) {
            return Err(Error::Unauthorized);
        }
        let msg = sealed.open(bytes)?;
        match self.process(msg) {
            Err(Error::Host(error)) => self.refuse(error),
            result => result,
        }
    }
    fn refuse(&mut self, error: worth_query_host::Error) -> Result<Option<Vec<u8>>, Error> {
        if let Some(reason @ worth_query_host::ReseedReason::Diverged) =
            self.replica.status()?.reseed
        {
            self.session
                .registration
                .issue(super::ReplicaIssue::Diverged);
            return self
                .sealed
                .as_mut()
                .ok_or(Error::Invalid)?
                .control(RESEED, &reseed_code(reason))
                .map(Some);
        }
        let issue = super::ReplicaIssue::classify(&error);
        self.session.registration.issue(issue);
        self.sealed
            .as_mut()
            .ok_or(Error::Invalid)?
            .control(super::REFUSED, &[issue.byte()])
            .map(Some)
    }
    fn process(&mut self, msg: super::Message) -> Result<Option<Vec<u8>>, Error> {
        let sealed = self.sealed.as_mut().ok_or(Error::Invalid)?;
        let bytes = match msg.kind {
            DATA if msg.handle == self.handle
                && msg.offset == self.staged.len()
                && !msg.data.is_empty() =>
            {
                if self.staged.len() + msg.data.len() > ReadReplica::<P>::MAX_PART {
                    return Err(Error::TooLarge);
                }
                self.staged.extend_from_slice(&msg.data);
                if msg.last {
                    let bytes = std::mem::take(&mut self.staged);
                    self.handle = self.handle.checked_add(1).ok_or(Error::Invalid)?;
                    if self.replica.receive(&mut self.inbox, &bytes)?.is_some() {
                        self.replica.apply()?;
                        sealed.control(ACK, &self.replica.resume()?)?
                    } else {
                        sealed.control(CREDIT, &[])?
                    }
                } else {
                    sealed.control(CREDIT, &[])?
                }
            }
            READ => {
                let (digest, _) = msg.data.split_first_chunk::<32>().ok_or(Error::Invalid)?;
                if let Ok(answer) = self.replica.respond(&msg.data)
                    && answer.len() <= CHUNK
                {
                    self.executed = self.executed.saturating_add(1);
                    sealed.control(ANSWER, &answer)?
                } else {
                    // Decline only this placement. The digest wakes the source
                    // to reopen locally without interrupting WAL delivery.
                    sealed.control(ANSWER, digest)?
                }
            }
            RESEED => {
                let reason = reseed_reason(&msg.data)?;
                self.replica.require_reseed(reason)?;
                if reason == worth_query_host::ReseedReason::Diverged {
                    self.session
                        .registration
                        .issue(super::ReplicaIssue::Diverged);
                    return Ok(None);
                }
                self.session
                    .registration
                    .issue(super::ReplicaIssue::Reseeding);
                sealed.control(RESUME, &self.replica.resume()?)?
            }
            super::REFUSED => {
                self.session
                    .registration
                    .issue(super::ReplicaIssue::parse(&msg.data)?);
                return Err(Error::Draining);
            }
            PING if msg.data.is_empty() => sealed.control(PING, &[])?,
            _ => return Err(Error::Invalid),
        };
        Ok(Some(bytes))
    }
}
impl<P> Drop for Follower<P> {
    fn drop(&mut self) {
        if let Some(sealed) = &self.sealed {
            self.replica.disconnect(sealed.id);
        }
    }
}
