use std::sync::{Arc, Mutex};

use tokio::sync::Notify;

use super::{
    source::{DisclosedView, SourceClosed},
    BackpressurePolicy, ProjectionDiffer,
};

pub(super) enum BufferedProjection {
    View(Arc<DisclosedView>),
    Closed(SourceClosed),
}

/// One latest authorized view. The lag policy limits the number of
/// undispatched disclosure changes, independent of the size of those views.
pub(super) struct ProjectionBuffer {
    pending: Mutex<Pending>,
    ready: Notify,
    policy: BackpressurePolicy,
}

struct Pending {
    latest: Arc<DisclosedView>,
    changes: usize,
    closed: Option<SourceClosed>,
}

impl ProjectionBuffer {
    pub(super) fn new(initial: Arc<DisclosedView>, policy: BackpressurePolicy) -> Self {
        Self {
            policy,
            pending: Mutex::new(Pending {
                latest: initial,
                changes: 0,
                closed: None,
            }),
            ready: Notify::new(),
        }
    }

    /// Returns false when the peer must reopen with a fresh snapshot.
    pub(super) fn observe(&self, next: DisclosedView) -> bool {
        let mut pending = self.pending.lock().unwrap();
        if ProjectionDiffer::between(&pending.latest, &next).is_empty() {
            return true;
        }
        if matches!(self.policy, BackpressurePolicy::Lagged { capacity } if pending.changes == capacity.get())
        {
            Self::finish(&mut pending, SourceClosed::Lagged);
            self.ready.notify_one();
            return false;
        }
        pending.changes = match self.policy {
            BackpressurePolicy::CoalesceLatest => 1,
            BackpressurePolicy::Lagged { .. } => pending.changes + 1,
        };
        pending.latest = Arc::new(next);
        self.ready.notify_one();
        true
    }

    pub(super) fn close(&self, reason: SourceClosed) {
        Self::finish(&mut self.pending.lock().unwrap(), reason);
        self.ready.notify_one();
    }

    fn finish(pending: &mut Pending, reason: SourceClosed) {
        pending.changes = 0;
        pending.latest = Arc::default();
        pending.closed = Some(reason);
    }

    pub(super) async fn next(&self) -> BufferedProjection {
        loop {
            if let Some(next) = self.take() {
                return next;
            }
            self.ready.notified().await;
        }
    }

    fn take(&self) -> Option<BufferedProjection> {
        let mut pending = self.pending.lock().unwrap();
        if let Some(closed) = pending.closed.take() {
            return Some(BufferedProjection::Closed(closed));
        }
        (std::mem::take(&mut pending.changes) != 0)
            .then(|| BufferedProjection::View(pending.latest.clone()))
    }
}
