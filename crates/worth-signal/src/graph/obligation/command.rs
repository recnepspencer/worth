//! Driver commands and their in-process completion authority.

use super::{AttemptId, Phase};
use crate::graph::NodeId;
use crate::time::Tick;
use std::sync::Arc;

/// Only the driver receiving a Start can return its result. The seal is
/// unique even between independent graphs with the same numeric ids.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompletionToken {
    pub(super) node: NodeId,
    pub(in crate::graph) attempt: AttemptId,
    seal: Arc<()>,
}

impl CompletionToken {
    pub(super) fn issue(node: NodeId, attempt: AttemptId) -> Self {
        Self {
            node,
            attempt,
            seal: Arc::new(()),
        }
    }

    pub(in crate::graph) fn matches(&self, other: &Self) -> bool {
        self == other && Arc::ptr_eq(&self.seal, &other.seal)
    }
}

/// What the host must do for an async node.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command<V> {
    /// Run `attempt` on `request` and report how it ended with
    /// [`Batch::complete`](crate::Batch::complete).
    Start {
        node: NodeId,
        attempt: AttemptId,
        request: V,
        token: CompletionToken,
    },
    /// Stop `attempt`: nothing waits on it any more. Its completion, if one
    /// comes, will be refused.
    Cancel { node: NodeId, attempt: AttemptId },
}

/// How an attempt ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Completion<V> {
    Succeeded(V),
    Failed,
}

/// What an async node serves its readers now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Serving<'a, V> {
    /// Nothing may be served yet.
    Loading,
    /// The result for the current request.
    Ready(&'a V),
    /// The last result, stale, within its revalidation window.
    StaleWhileRevalidating(&'a V),
    /// Every try at the current request failed.
    Failed,
}

// v2-guard: plain-data
/// One async node's obligation for in-process transfer. A running attempt
/// retains its private completion token. The node supplies its own policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObligationParts<V> {
    pub node: NodeId,
    pub phase: Phase,
    /// The id the next attempt takes.
    pub next_attempt: u64,
    /// The nodes waiting on the result.
    pub waiters: Vec<NodeId>,
    /// The request attempts run on.
    pub request: Option<V>,
    /// The last result published.
    pub result: Option<V>,
    /// When the result went stale, if it has.
    pub stale_since: Option<Tick>,
    /// An invalidation arrived during an attempt allowed to finish.
    pub rerun: bool,
    pub(super) issued: Option<CompletionToken>,
    pub(super) deferred: bool,
}
