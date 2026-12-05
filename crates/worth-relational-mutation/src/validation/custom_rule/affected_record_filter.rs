use std::collections::BTreeSet;

use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::contracts::transactions::data::primitives::EntityReference;
use crate::contracts::validation::data::descriptor::{
    CustomInvariantAccessContract, CustomInvariantAccessContractOwnerPort as _,
};
use crate::validation::engine::state_view::InvariantStateView;

pub(super) struct AffectedRecords<'view, 'state> {
    pub(super) entities: BTreeSet<EntityId>,
    pub(super) relations: BTreeSet<RelationId>,
    state: &'view InvariantStateView<'state>,
    before: Option<&'view InvariantStateView<'state>>,
    access: &'view CustomInvariantAccessContract,
}

impl<'view, 'state> AffectedRecords<'view, 'state> {
    pub(super) fn new(
        state: &'view InvariantStateView<'state>,
        before: Option<&'view InvariantStateView<'state>>,
        access: &'view CustomInvariantAccessContract,
    ) -> Self {
        Self {
            entities: BTreeSet::new(),
            relations: BTreeSet::new(),
            state,
            before,
            access,
        }
    }

    pub(super) fn endpoints(&mut self, source: &EntityReference, target: &EntityReference) {
        for reference in [source, target] {
            if let EntityReference::Existing(id) = reference {
                self.entity(*id);
            }
        }
    }

    pub(super) fn entity(&mut self, id: EntityId) -> bool {
        let affected = self
            .state
            .entity_metadata(id)
            .or_else(|| self.before.and_then(|view| view.entity_metadata(id)))
            .is_some_and(|metadata| self.access.affects_entity(metadata.kind_id));
        if affected {
            self.entities.insert(id);
        }
        affected
    }

    pub(super) fn relation(&mut self, id: RelationId) -> bool {
        let Some(metadata) = self
            .state
            .relation_metadata(id)
            .or_else(|| self.before.and_then(|view| view.relation_metadata(id)))
        else {
            return false;
        };
        self.entity(metadata.source);
        self.entity(metadata.target);
        let affected = self.access.affects_relation(metadata.kind_id);
        if affected {
            self.relations.insert(id);
        }
        affected
    }
}
