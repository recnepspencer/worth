use std::{collections::BTreeMap, num::NonZeroUsize, time::Duration};

use serde::{Deserialize, Serialize};

use super::{ProjectionCursor, ProjectionLease};

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionFreshnessPolicy {
    #[default]
    FreshSnapshot,
    ResumeFrom(ProjectionCursor),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackpressurePolicy {
    /// Keep the latest authorized view while the peer is waiting.
    CoalesceLatest,
    /// Require a fresh snapshot once the number of pending disclosed changes
    /// exceeds the limit. Only the latest view is retained.
    Lagged { capacity: NonZeroUsize },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectionRoutePolicy {
    pub lease_ttl: Duration,
    pub backpressure: BackpressurePolicy,
    pub allow_authorized_secret_reveal: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "frame", rename_all = "snake_case")]
pub enum ProjectionFrame<Q> {
    Snapshot {
        rows: BTreeMap<String, Q>,
        cursor: ProjectionCursor,
        lease: ProjectionLease,
    },
    Delta {
        peer_seq: u64,
        lease: ProjectionLease,
        upserts: BTreeMap<String, Q>,
        withdraws: Vec<String>,
        cursor: ProjectionCursor,
    },
    Heartbeat {
        lease: ProjectionLease,
    },
    Revoked {
        reason: ProjectionRevocationReason,
    },
    Lagged {
        resume_required: bool,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionRevocationReason {
    AuthorityChanged,
    LeaseExpired,
    Unavailable,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectionRequest<Q> {
    pub query: Q,
    pub freshness: ProjectionFreshnessPolicy,
    pub challenge: [u8; 32],
}
