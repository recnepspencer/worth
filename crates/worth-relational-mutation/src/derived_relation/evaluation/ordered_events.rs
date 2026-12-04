//! Integrate the complete event acquisition into the one evaluator's support.
use super::memo::Key;
use super::*;
use crate::contracts::derived_relation::definition::DerivedRelationIdentity;
use crate::derived_relation::ordered_events::{self, EventMemo, Recipe};
use std::collections::btree_map::Entry;

#[derive(Default)]
pub(super) struct InverseEventMemos(BTreeMap<(DerivedRelationIdentity, usize), EventMemo>);

impl<Port: SourceRead> Evaluation<'_, Port> {
    pub(super) fn ordered_events(&mut self, key: Key, recipe: Recipe) -> Result<(), Denial> {
        let anchor = key
            .anchor
            .entity()
            .ok_or(DefinitionDenial::InvalidMemberDomain)?;
        let members = if key.reverse {
            self.event_memos.for_node(&key, self.read)?.inverse(
                self.registry,
                &key.definition,
                recipe,
                anchor,
                self.read,
            )?
        } else {
            let acquired =
                ordered_events::forward(self.registry, &key.definition, recipe, anchor, self.read)?;
            self.collect_event_support(acquired.support)?;
            acquired.members
        };
        self.save(key, members)
    }

    pub(super) fn collect_inverse_event_support(&mut self) -> Result<(), Denial> {
        if self.retain_support {
            for memo in std::mem::take(&mut self.event_memos.0).into_values() {
                self.collect_event_support(memo.into_support())?;
            }
        }
        Ok(())
    }

    fn collect_event_support(&mut self, support: Vec<Data>) -> Result<(), Denial> {
        if !self.retain_support {
            return Ok(());
        }
        for data in support {
            let (entities, relations, adjacency) =
                worth_relational_contracts::internal_port::derived_relation::read::take_dependencies(data);
            for (entity, kind) in entities {
                self.read.checkpoint(1)?;
                if !self.entities.contains_key(&entity) {
                    self.read
                        .retain(size_of::<(EntityId, KindId)>() + 4 * size_of::<usize>())?;
                    self.entities.insert(entity, kind);
                }
            }
            for record in relations {
                self.read.checkpoint(1)?;
                if !self.relations.contains_key(&record.relation_id) {
                    self.read
                        .retain(size_of::<StructuralRelationRecord>() + 4 * size_of::<usize>())?;
                    self.relations.insert(record.relation_id, record);
                }
            }
            for probe in adjacency {
                self.read.checkpoint(1)?;
                if !self.adjacency.contains(&probe) {
                    self.read
                        .retain(size_of::<Adjacency>() + 4 * size_of::<usize>())?;
                    self.adjacency.insert(probe);
                }
            }
        }
        Ok(())
    }
}

impl InverseEventMemos {
    fn for_node(
        &mut self,
        key: &Key,
        read: &mut impl SourceRead,
    ) -> Result<&mut EventMemo, Denial> {
        // A registered definition's identity is unique in this evaluation's
        // exact registry. The node distinguishes separate ordered recipes.
        let identity = &key.definition.parts().identity;
        let names = identity
            .schema
            .0
            .len()
            .checked_add(identity.name.len())
            .ok_or(DefinitionDenial::WorkBudgetExceeded)?;
        let levels = (usize::BITS - self.0.len().max(1).leading_zeros()) as usize;
        let work = names
            .checked_add(size_of::<(DerivedRelationIdentity, usize)>())
            .and_then(|width| width.checked_mul(11)?.checked_mul(levels))
            .ok_or(DefinitionDenial::WorkBudgetExceeded)?;
        read.checkpoint(work)?;
        read.retain(names)?;
        match self.0.entry((identity.clone(), key.node)) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                read.retain(
                    size_of::<((DerivedRelationIdentity, usize), EventMemo)>()
                        + 4 * size_of::<usize>(),
                )?;
                Ok(entry.insert(EventMemo::default()))
            }
        }
    }
}
