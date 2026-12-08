use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use tokio::sync::watch;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal,
        product::WorthQueryProductBranch,
    },
    Home, InstallableProgram, Session,
};

use super::LiveWorker;
use crate::server::{ConnectionLease, Phase, RequestLease};

/// Keeps the original HTTP admission charged until an owned stream settles.
pub(crate) struct StreamLease {
    pub(crate) request: Arc<RequestLease>,
    pub(crate) _connection: Arc<ConnectionLease>,
    pub(crate) phase: watch::Receiver<Phase>,
}

pub(crate) struct StreamContext<S: ApplicationSchema, P: InstallableProgram<Schema = S>> {
    pub(crate) home: Arc<Home<P>>,
    pub(crate) principal: WorthQueryAuthenticatedExternalPrincipal<S>,
    pub(crate) branch: WorthQueryProductBranch,
    pub(crate) timeout: Duration,
    pub(crate) message_bytes: usize,
    pub(crate) worker: LiveWorker,
    pub(crate) opened_sessions: Arc<AtomicU64>,
    // Home and subscription resources must drop before the final lease.
    pub(crate) lease: StreamLease,
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> StreamContext<S, P> {
    pub(super) fn session(&self) -> Session<'_, P> {
        self.opened_sessions.fetch_add(1, Ordering::Relaxed);
        self.home
            .session(&self.principal)
            .on_branch(self.branch)
            .with_deadline(Some(Instant::now() + self.timeout))
            .with_cancellation(self.lease.request.cancellation.token())
    }

    pub(super) fn phase(&self) -> watch::Receiver<Phase> {
        self.lease.phase.clone()
    }
}
