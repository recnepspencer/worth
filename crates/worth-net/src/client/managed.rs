use super::{RecordLayer, UnbufferedClientConnection, WorthNetClient};
use crate::{lease, replica::Follower, Error, ReplicaIssue, ReplicaRegistration};
use mio::{Events, Interest};
use std::{
    io::{self, Read},
    net::SocketAddr,
    time::Duration,
};
use worth_http::{ConnectionId, SlabReactor};
use worth_query_host::{Clock, SystemClock};

impl<P> WorthNetClient<P> {
    /// Drive a registered follower on the WorthFrame reactor until cancelled.
    /// A failed session loses all challenges, keys, credits and partial input.
    pub fn run_follower(mut self, address: SocketAddr) -> Result<(), Error> {
        let follower = self.follower.as_ref().ok_or(Error::Configuration)?;
        let replica = follower.replica.clone();
        let registration = follower.session.registration.clone();
        let mut reactor = SlabReactor::new()?;
        registration.wake_with(reactor.waker().clone());
        let _owner = registration.hold()?;
        let clock = SystemClock::new();
        while !registration.status().cancelled {
            self.connect_once(&mut reactor, address, &registration, &clock);
            self.withdraw();
            if registration.status().cancelled {
                break;
            }
            reactor.wait(Some(Duration::from_millis(250)))?;
            if registration.status().cancelled {
                break;
            }
            self.restart(&registration, &replica)?;
        }
        Ok(())
    }
    fn connect_once(
        &mut self,
        reactor: &mut SlabReactor<()>,
        address: SocketAddr,
        registration: &ReplicaRegistration,
        clock: &SystemClock,
    ) {
        let Ok(id) = reactor.connect((), address) else {
            registration.issue(ReplicaIssue::Disconnected);
            return;
        };
        let result = self.drive(reactor, id, registration, clock);
        reactor.disconnect(id);
        match result {
            Err(Error::Unauthorized) => registration.issue(ReplicaIssue::Unauthorized),
            Err(Error::Invalid) => registration.issue(ReplicaIssue::Invalid),
            Err(Error::TooLarge) => registration.issue(ReplicaIssue::TooLarge),
            Err(Error::Host(error)) => registration.issue(ReplicaIssue::classify(&error)),
            Err(
                Error::Transport
                | Error::Edge(_)
                | Error::Configuration
                | Error::Busy
                | Error::Draining,
            )
            | Ok(()) => {}
        }
    }
    fn restart(
        &mut self,
        registration: &ReplicaRegistration,
        replica: &worth_query_host::ReadReplica<P>,
    ) -> Result<(), Error> {
        let session = match registration.hold() {
            Ok(session) => session,
            Err(Error::Draining) => return Ok(()),
            Err(e) => return Err(e),
        };
        let tls = UnbufferedClientConnection::new(self.config.clone(), self.name.clone())
            .map_err(|_| Error::Configuration)?;
        self.tls = RecordLayer::new(tls);
        self.decoder = Default::default();
        let (follower, hello) = Follower::new(replica, session)?;
        self.closed = false;
        self.follower = Some(Box::new(follower));
        self.outgoing.push_back(hello);
        Ok(())
    }
    fn drive(
        &mut self,
        reactor: &mut SlabReactor<()>,
        id: ConnectionId,
        registration: &ReplicaRegistration,
        clock: &SystemClock,
    ) -> Result<(), Error> {
        let mut events = Events::with_capacity(8);
        let mut buffer = [0; crate::MAX_FRAME_BYTES];
        let now = || clock.wall().map_err(|_| Error::Transport);
        let mut deadline = now()?.unix_micros().saturating_add(lease::LIFETIME);
        while !registration.status().cancelled {
            let at = now()?.unix_micros();
            if at >= deadline {
                registration.issue(ReplicaIssue::Timeout);
                return Err(Error::Transport);
            }
            reactor.ready(&mut events, reactor.next_timeout(at, |()| Some(deadline)))?;
            if registration.status().cancelled {
                break;
            }
            let mut io = reactor.take_socket(id)?;
            if io.take_error().map_err(|_| Error::Transport)?.is_some() {
                return Err(Error::Transport);
            }
            loop {
                let n = match io.read(&mut buffer) {
                    Ok(0) => return Err(Error::Transport),
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => 0,
                    Err(_) => return Err(Error::Transport),
                };
                if !self
                    .step(buffer.get(..n).ok_or(Error::Invalid)?, &mut io, now()?)?
                    .is_empty()
                {
                    return Err(Error::Unauthorized);
                }
                if n == 0 {
                    break;
                }
                deadline = now()?.unix_micros().saturating_add(lease::LIFETIME);
            }
            let interest = if self.wants_write() {
                Interest::READABLE.add(Interest::WRITABLE)
            } else {
                Interest::READABLE
            };
            reactor.rearm(id, io, interest)?;
        }
        Ok(())
    }
}
