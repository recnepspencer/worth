use crate::{
    admission, live::Alarm, AuthenticatedCaller, Error, HttpAuthenticator, HttpLimits,
    WorthHttpRouter,
};
use http::HeaderMap;
use mio::Waker;
use std::{
    num::NonZeroUsize,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};
use worth_query_decl::lowering::ProgramScope;
use worth_query_decl::{EntityId, PurposeId, Timestamp, WorthProgram};
use worth_query_host::{Home, Session};
use worth_signal::DeliveryCursor;

pub struct WorthHttpServer<P: ProgramScope> {
    pub(crate) home: Home<P>,
    pub(crate) router: WorthHttpRouter<P>,
    pub(crate) limits: HttpLimits,
    auth: Box<dyn HttpAuthenticator>,
    admission: Arc<Admission>,
}

#[derive(Default)]
struct Counts {
    draining: bool,
    connections: u32,
    requests: u32,
}

struct Admission {
    counts: Mutex<Counts>,
    drained: Condvar,
    /// Wakes every attached reactor to observe the drain.
    drains: Alarm,
}

pub(crate) struct Permit {
    gate: Arc<Admission>,
    connection: bool,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut counts = self.gate.counts.lock().unwrap_or_else(|e| e.into_inner());
        if self.connection {
            counts.connections -= 1;
        } else {
            counts.requests -= 1;
        }
        if counts.draining {
            self.gate.drained.notify_all();
        }
    }
}

/// A client cannot name the principal directly. Only the hosting credential
/// verifier and an active directory record can create this value.
pub(crate) struct Caller(Box<AuthenticatedCaller>);

/// A caller found active by this turn's standing check. Only
/// [`WorthHttpServer::standing`] makes one, and a session opens only from one.
pub(crate) struct Standing {
    principal: EntityId,
    purpose: Option<PurposeId>,
}

impl Caller {
    pub fn expires_at(&self) -> Option<Timestamp> {
        self.0.expires_at
    }
}

pub(crate) fn listen(alarm: &DeliveryCursor<()>, waker: &Arc<Waker>) -> Result<(), Error> {
    let waker = waker.clone();
    alarm
        .listen(move || drop(waker.wake()))
        .map_err(|_| Error::Transport)
}

impl<P: WorthProgram> WorthHttpServer<P> {
    pub fn new(
        home: Home<P>,
        router: WorthHttpRouter<P>,
        auth: impl HttpAuthenticator,
        limits: HttpLimits,
    ) -> Result<Self, Error> {
        if limits.max_connections == 0
            || limits.max_concurrent_requests == 0
            || !(1..=256).contains(&limits.protocol_handlers)
            || worth_query_host::TickSpan::from_whole_micros(limits.keepalive_timeout).is_none()
            || router.required_body_bytes() > limits.max_body_bytes
            || limits.max_header_bytes == 0
            || !(1..=128).contains(&limits.max_headers)
            || limits.max_queued_frames == 0
            || limits.max_queued_bytes == 0
            || limits.read_timeout.is_zero()
            || limits.write_timeout.is_zero()
        {
            return Err(Error::Configuration);
        }
        Ok(Self {
            home,
            router,
            auth: Box::new(auth),
            limits,
            admission: Arc::new(Admission {
                counts: Mutex::default(),
                drained: Condvar::new(),
                drains: Alarm::new(NonZeroUsize::MIN),
            }),
        })
    }

    pub(crate) fn attach(&self, waker: &Arc<Waker>) -> Result<DeliveryCursor<()>, Error> {
        let state = self.admission.counts.lock().map_err(|_| Error::Transport)?;
        if state.draining {
            return Err(Error::Draining);
        }
        let drains = self.admission.drains.cursor();
        listen(&drains, waker)?;
        Ok(drains)
    }

    pub(crate) fn admit(&self, connection: bool) -> Result<Permit, Error> {
        let mut counts = self.admission.counts.lock().map_err(|_| Error::Transport)?;
        if counts.draining {
            return Err(Error::Draining);
        }
        let (count, max) = if connection {
            (&mut counts.connections, self.limits.max_connections)
        } else {
            (&mut counts.requests, self.limits.max_concurrent_requests)
        };
        if *count >= max {
            return Err(Error::Busy);
        }
        *count += 1;
        Ok(Permit {
            gate: self.admission.clone(),
            connection,
        })
    }

    /// The credential's caller. Its standing is checked by [`Self::standing`].
    pub(crate) fn authenticate(&self, headers: &HeaderMap) -> Result<Caller, Error> {
        let caller = self
            .auth
            .authenticate(headers, self.home.clock()?)
            .ok_or(Error::Unauthorized)?;
        Ok(Caller(Box::new(caller)))
    }

    /// When the authenticator next has to be asked whether `caller` stands.
    pub(crate) fn standing_deadline(&self, caller: &Caller, now: Timestamp) -> Option<Timestamp> {
        self.auth.standing_deadline(&caller.0, now)
    }

    /// The one standing gate: the directory record is active now. Each
    /// turn that serves a caller asks once and acts on the witness.
    pub(crate) fn standing(&self, caller: &Caller) -> Result<Standing, Error> {
        Ok(Standing {
            principal: admission::active(&self.home, self.auth.as_ref(), &caller.0)?,
            purpose: caller.0.purpose,
        })
    }

    pub(crate) fn open_session(&self, standing: &Standing) -> Result<Session<P>, Error> {
        Ok(self
            .home
            .session(standing.principal)?
            .with_purpose(standing.purpose))
    }

    pub(crate) fn draining(&self) -> bool {
        self.admission.counts.lock().map_or(true, |c| c.draining)
    }

    pub fn begin_drain(&self) {
        self.admission
            .counts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .draining = true;
        self.admission.drains.publish(()).notify();
    }

    /// Run from the owner while reactors continue driving admitted work.
    /// A timeout leaves the home open for a later completion attempt.
    pub fn shutdown(&self, deadline: Duration) -> Result<(), Error> {
        self.begin_drain();
        let gate = &self.admission;
        let state = gate.counts.lock().map_err(|_| Error::Transport)?;
        let (state, _) = gate
            .drained
            .wait_timeout_while(state, deadline, |s| s.requests != 0 || s.connections != 0)
            .map_err(|_| Error::Transport)?;
        if state.connections != 0 || state.requests != 0 {
            return Err(Error::Deadline);
        }
        drop(state);
        self.home.close()?;
        Ok(())
    }
}
