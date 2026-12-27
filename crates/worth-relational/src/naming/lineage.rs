//! A read-only view of one name's lineage record.

use std::marker::PhantomData;

use super::name::{Discriminator, EntityName, NameKind, PersistentName};
use super::record::{LineageOp, Record};

impl Record {
    /// The holder's last placements survive retirement, even if neither
    /// head has a directory or index row for it anymore.
    pub fn holder_rows(&self) -> impl Iterator<Item = worth_authz::RowRef> + '_ {
        self.disclosers()
            .into_iter()
            .zip(&self.scopes)
            .map(|(entity, scope)| worth_authz::RowRef::new(entity, *scope))
    }
}

/// One name's lineage as a branch records it.
pub struct Lineage<K> {
    pub(crate) record: Record,
    pub(crate) kind: PhantomData<fn() -> K>,
}

impl<K: NameKind> Lineage<K> {
    pub(crate) fn new(record: Record) -> Self {
        Self {
            record,
            kind: PhantomData,
        }
    }

    pub fn name(&self) -> PersistentName<K> {
        PersistentName::minted(self.record.name)
    }

    /// The operation that made or last changed the name.
    pub fn op(&self) -> LineageOp {
        self.record.op
    }

    pub fn is_live(&self) -> bool {
        self.record.state.is_live()
    }

    /// What the name is held by now (a retired name keeps its last holder).
    pub fn target(&self) -> Option<K::Target> {
        K::target(self.record.name, self.record.state.holder())
    }

    /// The names it was minted from, ascending.
    pub fn parents(&self) -> Vec<PersistentName<K>> {
        self.record
            .parents
            .iter()
            .map(|p| PersistentName::minted(*p))
            .collect()
    }

    /// The names it split or merged into.
    pub fn successors(&self) -> Vec<PersistentName<K>> {
        self.record
            .successors
            .iter()
            .map(|s| PersistentName::minted(*s))
            .collect()
    }

    /// The finite discriminator, absent for a typed side.
    pub fn discriminator(&self) -> Option<u64> {
        match self.record.discriminator {
            Discriminator::Finite(word) => Some(word),
            Discriminator::Typed(_) => None,
        }
    }

    /// A group's member entity names, ascending; empty for other kinds.
    pub fn members(&self) -> Vec<EntityName> {
        self.record
            .members
            .iter()
            .map(|m| PersistentName::minted(*m))
            .collect()
    }
}

/// A live entity name and its immediately adjacent visible names. Raw
/// operation tags and discriminators could expose an invisible split.
/// The entity coordinate is typed by the consumer facade.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntityLineage<T> {
    pub entity: T,
    pub name: EntityName,
    pub parents: Vec<EntityName>,
    pub successors: Vec<EntityName>,
}

impl<T> EntityLineage<T> {
    /// The same lineage of the row `entity` names in the facade's terms.
    pub fn of<U>(self, entity: U) -> EntityLineage<U> {
        EntityLineage {
            entity,
            name: self.name,
            parents: self.parents,
            successors: self.successors,
        }
    }
}

impl EntityLineage<worth_id::EntityId> {
    pub(crate) fn visible<S: super::LineageSource>(
        source: &mut S,
        entity: worth_id::EntityId,
        name: EntityName,
    ) -> Result<Option<Self>, S::Fault> {
        use super::OfEntity;
        let Some(mut record) = source.record(name.id())? else {
            return Ok(None);
        };
        if record.kind != OfEntity::TAG || !source.visible(&record)? {
            return Ok(None);
        }
        for links in [&mut record.parents, &mut record.successors] {
            for peer in std::mem::take(links) {
                if let Some(found) = source.record(peer)?
                    && found.kind == OfEntity::TAG
                    && source.visible(&found)?
                {
                    links.push(peer);
                }
            }
        }
        let lineage = Lineage::<OfEntity>::new(record);
        Ok(Some(EntityLineage {
            entity,
            name,
            parents: lineage.parents(),
            successors: lineage.successors(),
        }))
    }
}
