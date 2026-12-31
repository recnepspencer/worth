//! Refusal payloads rendered in consumer terms, never as Rust identifiers.

use std::fmt;

use worth_value::PersistentNameId;

use super::ConflictReason;
use crate::lifecycle::HolderCensus;
use crate::naming::NameHolder;

pub(super) const fn conflict_cause(reason: ConflictReason) -> &'static str {
    match reason {
        ConflictReason::ReadSetChanged => "a row or range the action read has changed",
        ConflictReason::WriteWrite => "another commit wrote a row the action wrote",
        ConflictReason::Rewound => "the branch was rewound by undo or redo",
        ConflictReason::ObservationUnavailable => "a required observation changed or expired",
        ConflictReason::BranchGone => "the branch the action began on was deleted",
    }
}

/// A persistent name as lowercase hex.
pub(super) struct Name(pub(super) PersistentNameId);

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .to_bytes()
            .iter()
            .try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

pub(super) struct Holder(pub(super) NameHolder);

impl fmt::Display for Holder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            NameHolder::Entity(entity) => write!(f, "entity {}", entity.diagnostic()),
            NameHolder::Relation(edge) => write!(
                f,
                "the relation {} edge from {} to {}",
                edge.relation(),
                edge.from().diagnostic(),
                edge.to().diagnostic()
            ),
            NameHolder::Group => f.write_str("a group"),
        }
    }
}

pub(super) struct Census(pub(super) HolderCensus);

impl fmt::Display for Census {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let census = self.0;
        write!(
            f,
            "{} sessions, {} pinned snapshots, {} workspace gestures, {} subscriptions, \
             {} blob staging leases, {} in-flight effects",
            census.sessions,
            census.pinned_snapshots,
            census.workspace_gestures,
            census.live_subscriptions,
            census.blob_staging_leases,
            census.in_flight_effects
        )
    }
}

pub(super) struct Output(pub(super) crate::ProducerLabel);

impl fmt::Display for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = self.0;
        match label.field {
            Some(field) => write!(f, "`{}.{field}`", label.producer),
            None => write!(f, "`{}`", label.producer),
        }
    }
}
