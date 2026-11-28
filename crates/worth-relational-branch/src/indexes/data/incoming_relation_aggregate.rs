//! Persistent target totals and strict live source membership of one generation.
use super::join_leg_state::JoinLegState;
use super::DerivedIndexEntryMap;
use crate::identity::data::EntityId;
use serde::{Deserialize, Serialize};
use worth_relational_contracts::internal_port::indexes::data::incoming_relation_aggregate::IncomingRelationAggregateState;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingRelationAggregateIndex {
    pub totals: DerivedIndexEntryMap<EntityId, IncomingRelationAggregateState>,
    pub outgoing: JoinLegState,
}

impl IncomingRelationAggregateIndex {
    pub fn is_empty(&self) -> bool {
        self.totals.is_empty() && self.outgoing.relation_count() == 0
    }
}
