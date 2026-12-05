//! Every cancellation one run observes: its parent run's, its lease
//! lineage's and its serial request's. A child shares its parent's chain and
//! adds a link only for a source that chain does not already observe, so a
//! nested scope under the same lease or serial request builds no lineage of
//! its own.
use std::sync::Arc;

use crate::authority::{CancellationToken, ExecutionLeaseStatus, ExecutionResourceLease};

#[derive(Clone, Default)]
pub(crate) struct CancellationLineage {
    head: Option<CancellationLink>,
    /// Sources inherited by position, repeats included: the count a cloned
    /// per-run token list held, which framework memory admission charges.
    inherited_len: usize,
}

#[derive(Clone)]
struct CancellationLink {
    origin: CancellationOrigin,
    parent: Option<Arc<CancellationLink>>,
}

#[derive(Clone)]
enum CancellationOrigin {
    /// One lease node and all of its ancestors.
    Lease(ExecutionLeaseStatus),
    Request(CancellationToken),
}

impl CancellationLineage {
    pub(super) fn with_lease(mut self, lease: &ExecutionResourceLease<'_>) -> Self {
        self.inherited_len += lease.lineage_depth();
        let status = lease.status();
        let observed = matches!(
            self.head.as_ref(),
            Some(CancellationLink { origin: CancellationOrigin::Lease(head), parent: _ })
                if head.covers(&status)
        );
        if !observed {
            self.push(CancellationOrigin::Lease(status));
        }
        self
    }

    pub(super) fn with_request(mut self, token: CancellationToken) -> Self {
        self.inherited_len += 1;
        let observed = matches!(
            self.head.as_ref(),
            Some(CancellationLink { origin: CancellationOrigin::Request(head), parent: _ })
                if head.same_source(&token)
        );
        if !observed {
            self.push(CancellationOrigin::Request(token));
        }
        self
    }

    fn push(&mut self, origin: CancellationOrigin) {
        let parent = self.head.take().map(Arc::new);
        self.head = Some(CancellationLink { origin, parent });
    }

    pub(super) fn inherited_len(&self) -> usize {
        self.inherited_len
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.links().any(|link| match &link.origin {
            CancellationOrigin::Lease(status) => status.is_cancelled(),
            CancellationOrigin::Request(token) => token.is_cancelled(),
        })
    }

    /// Each distinct token, for a worker that outlives this run.
    pub(super) fn tokens(&self) -> impl Iterator<Item = CancellationToken> + '_ {
        self.links().flat_map(|link| {
            let (lease, request) = match &link.origin {
                CancellationOrigin::Lease(status) => (Some(status.cancellation_tokens()), None),
                CancellationOrigin::Request(token) => (None, Some(token.clone())),
            };
            lease.into_iter().flatten().chain(request)
        })
    }

    fn links(&self) -> impl Iterator<Item = &CancellationLink> {
        std::iter::successors(self.head.as_ref(), |link| link.parent.as_deref())
    }
}
