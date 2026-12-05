//! Custody held for one producer decision.
use std::collections::{BTreeMap, BTreeSet};
use worth_relational::facade::identity::EntityId;

#[derive(Default)]
pub(crate) struct SettledUpstreamReads {
    pub(crate) family: Option<&'static str>,
    pub(crate) upstream: &'static [&'static str],
    pub(crate) admitted_upstream_entities: BTreeSet<EntityId>,
    pub(crate) admitted_scopes: BTreeMap<EntityId, BTreeSet<&'static str>>,
    pub(crate) reservations: Vec<worth_execution::ExecutionMemoryReservation>,
}
