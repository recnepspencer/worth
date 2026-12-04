//! Ordered physical-event membership, retaining one original-side acquisition.
use super::evaluation::{evaluate_position, insert_member, SourceRead};
use crate::contracts::derived_relation::definition::{
    DerivedRelationDenial as Definition, DerivedRelationHandle as Handle,
};
use crate::contracts::derived_relation::read::DerivedRelationData as Data;
use crate::contracts::derived_relation::read_denial::DerivedRelationReadDenial as Denial;
use crate::contracts::graph_member::key::NativeMemberKey as Member;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::contracts::schema::data::RelationalSchemaRegistry;
use std::collections::{BTreeMap, BTreeSet};

pub mod affected;
pub mod chain;
pub mod membership;

#[derive(Clone, Copy)]
pub(in crate::internal_port::derived_relation) struct Recipe {
    pub predecessor: usize,
    pub introduced: usize,
    pub retired: usize,
}

pub(in crate::internal_port::derived_relation) struct Acquisition {
    pub members: BTreeSet<Member>,
    pub support: Vec<Data>,
}

pub(super) fn forward(
    registry: &RelationalSchemaRegistry,
    definition: &Handle,
    recipe: Recipe,
    anchor: EntityId,
    read: &mut impl SourceRead,
) -> Result<Acquisition, Denial> {
    let mut memo = EventMemo::default();
    let mut source = EventSource::new(registry, definition, recipe, read, &mut memo);
    Ok(Acquisition {
        members: membership::forward(&mut source, anchor)?,
        support: memo.support,
    })
}

impl EventMemo {
    pub(super) fn inverse(
        &mut self,
        registry: &RelationalSchemaRegistry,
        definition: &Handle,
        recipe: Recipe,
        row: EntityId,
        read: &mut impl SourceRead,
    ) -> Result<BTreeSet<Member>, Denial> {
        membership::inverse(
            &mut EventSource::new(registry, definition, recipe, read, self),
            row,
        )
    }

    pub(super) fn into_support(self) -> Vec<Data> {
        self.support
    }
}

/// One recipe in one immutable evaluation side. Owns both positive and
/// negative leaf acquisitions and the topology validated against them.
#[derive(Default)]
pub(super) struct EventMemo {
    support: Vec<Data>,
    leaves: BTreeMap<(usize, bool, EntityId), usize>,
    valid_prefix: BTreeSet<EntityId>,
    validated_successors: BTreeSet<EntityId>,
}

struct EventSource<'a, Port> {
    registry: &'a RelationalSchemaRegistry,
    definition: &'a Handle,
    recipe: Recipe,
    read: &'a mut Port,
    memo: &'a mut EventMemo,
}
impl<'a, Port: SourceRead> EventSource<'a, Port> {
    fn new(
        registry: &'a RelationalSchemaRegistry,
        definition: &'a Handle,
        recipe: Recipe,
        read: &'a mut Port,
        memo: &'a mut EventMemo,
    ) -> Self {
        Self {
            registry,
            definition,
            recipe,
            read,
            memo,
        }
    }
    fn leaf(&mut self, node: usize, anchor: EntityId, reverse: bool) -> Result<usize, Denial> {
        let key = (node, reverse, anchor);
        let levels = (usize::BITS - self.memo.leaves.len().max(1).leading_zeros()) as usize;
        self.read.checkpoint(
            size_of_val(&key)
                .checked_mul(11)
                .and_then(|n| n.checked_mul(levels))
                .ok_or(Definition::WorkBudgetExceeded)?,
        )?;
        if let Some(index) = self.memo.leaves.get(&key) {
            return Ok(*index);
        }
        // Registration permits only literal Stored nodes here, so this cannot
        // recurse into another event fold or create a temporary recipe issuer.
        let data = evaluate_position(
            self.registry,
            self.definition,
            node,
            reverse,
            anchor.into(),
            self.read,
        )?;
        let index = self.memo.support.len();
        super::support::push(self.read, &mut self.memo.support, data)?;
        self.read
            .retain(size_of_val(&key) + size_of::<usize>() + 4 * size_of::<usize>())?;
        self.memo.leaves.insert(key, index);
        Ok(index)
    }
    fn next(&mut self, event: EntityId) -> Result<Option<(EntityId, RelationId)>, Denial> {
        let index = self.leaf(self.recipe.predecessor, event, false)?;
        // Raw records, not endpoint deduplication, prove the chain premise.
        match self.memo.support[index].physical_relations() {
            [] => Ok(None),
            [record] => Ok(Some((record.target, record.relation_id))),
            _ => Err(Definition::InvalidEventChain.into()),
        }
    }
    fn targets(
        &mut self,
        node: usize,
        event: EntityId,
        reverse: bool,
    ) -> Result<Vec<EntityId>, Denial> {
        let index = self.leaf(node, event, reverse)?;
        let count = self.memo.support[index].endpoints().len();
        self.read.retain(
            count
                .checked_mul(size_of::<EntityId>())
                .ok_or(Definition::WorkBudgetExceeded)?,
        )?;
        let mut output = Vec::new();
        output
            .try_reserve_exact(count)
            .map_err(|_| allocation_failed())?;
        for member in self.memo.support[index].endpoints() {
            self.read.checkpoint(1)?;
            output.push(member.entity().ok_or(Definition::InvalidMemberDomain)?);
        }
        Ok(output)
    }
    fn retired_at(&mut self, event: EntityId, row: EntityId) -> Result<bool, Denial> {
        let index = self.leaf(self.recipe.retired, event, false)?;
        let endpoints = self.memo.support[index].endpoints();
        let levels = (usize::BITS - endpoints.len().max(1).leading_zeros()) as usize;
        self.read.checkpoint(levels)?;
        Ok(endpoints.binary_search(&Member::Entity(row)).is_ok())
    }
    fn known_prefix(&mut self, event: EntityId) -> Result<bool, Denial> {
        self.prefix_work(self.memo.valid_prefix.len())?;
        Ok(self.memo.valid_prefix.contains(&event))
    }
    fn remember_prefix(&mut self, event: EntityId) -> Result<(), Denial> {
        if !self.known_prefix(event)? {
            self.read
                .retain(size_of::<EntityId>() + 4 * size_of::<usize>())?;
            self.memo.valid_prefix.insert(event);
        }
        Ok(())
    }
    fn prefix_work(&mut self, count: usize) -> Result<(), Denial> {
        let levels = (usize::BITS - count.max(1).leading_zeros()) as usize;
        self.read.checkpoint(
            levels
                .checked_mul(11)
                .ok_or(Definition::WorkBudgetExceeded)?,
        )
    }
}
fn allocation_failed() -> Denial {
    Denial::Request(
        crate::contracts::execution::denial_cause::RelationalExecutionDenialCause::AllocationFailed,
    )
}
