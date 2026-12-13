//! Persistent names as an audience sees them. Only disclosed holders
//! appear in answers. A hidden live descendant can keep an exact lookup
//! ambiguous without revealing its identity or placement.

use worth_id::EntityId;
use worth_value::PersistentNameId;

use super::ReadView;
use crate::naming::{
    holder_key, lineage_key, resolve_raw, typed, EntityName, GroupName, Lineage, LineageSource,
    NameHolder, NameKind, NameSelection, NameState, OfEntity, OfGroup, PersistentName, Record,
    RelationEdge, RelationName, ResolvedName,
};
use crate::rows::{out_key, NameHolderRow};
use crate::Error;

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

impl LineageSource for &ReadView {
    type Fault = Error;

    fn record(&mut self, name: PersistentNameId) -> Result<Option<Record>, Error> {
        self.rows()
            .get(&lineage_key(name))?
            .map(|row| Record::decode(row.cell()))
            .transpose()
    }

    /// A live holder by what the audience sees now; a retired one by the
    /// scopes it was last placed in, so a name never outlives the
    /// disclosure of what it named. A group, live or retired, by the
    /// members the audience sees now.
    fn visible(&mut self, record: &Record) -> Result<bool, Error> {
        match record.state {
            NameState::Live {
                holder: NameHolder::Entity(entity),
            } => return self.exists(entity),
            NameState::Live {
                holder: NameHolder::Relation(edge),
            } => return self.edge_visible(edge),
            NameState::Live {
                holder: NameHolder::Group,
            }
            | NameState::Retired {
                last_holder: NameHolder::Group,
            } => return Ok(!self.members_of(record)?.is_empty()),
            NameState::Retired { .. } => {}
        };
        if let Some(owner) = record.owner
            && !self.exists(owner)?
        {
            return Ok(false);
        }
        let entities = record.disclosers();
        if entities.len() != record.scopes.len() {
            return Ok(false);
        }
        for (entity, scope) in entities.into_iter().zip(&record.scopes) {
            if !self.may_see(entity, *scope)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl ReadView {
    fn edge_visible(&self, edge: RelationEdge) -> Result<bool, Error> {
        Ok(self.exists(edge.from())?
            && self.exists(edge.to())?
            && self
                .rows()
                .get(&out_key(edge.from(), edge.relation(), edge.to()))?
                .is_some())
    }

    /// The visible live holders of a group's members.
    fn members_of(&self, group: &Record) -> Result<Vec<EntityId>, Error> {
        let mut visible = Vec::new();
        for member in &group.members {
            let Some(row) = self.rows().get(&lineage_key(*member))? else {
                continue;
            };
            let record = Record::decode(row.cell())?;
            if let NameState::Live {
                holder: NameHolder::Entity(entity),
            } = record.state
                && self.exists(entity)?
            {
                visible.push(entity);
            }
        }
        visible.sort_unstable();
        Ok(visible)
    }

    /// The live name `holder` holds, if the audience may see the holder.
    fn held_by(&self, holder: NameHolder) -> Result<Option<PersistentNameId>, Error> {
        let Some(key) = holder_key(holder) else {
            return Ok(None);
        };
        let Some(row) = self.rows().get(&key)? else {
            return Ok(None);
        };
        let name = NameHolderRow::decode(row.cell())?.name;
        let record = (&mut &*self).record(name)?;
        Ok(record
            .filter(|record| record.state == NameState::Live { holder })
            .map(|_| name))
    }

    /// The name `entity` holds; `None` when it holds none or the audience
    /// may not see it.
    pub fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        if !self.exists(entity)? {
            return Ok(None);
        }
        Ok(self
            .held_by(NameHolder::Entity(entity))?
            .map(PersistentName::minted))
    }

    /// The live name this entity holds and its immediate disclosed links.
    /// The holder index is the only entry point, including after reopen.
    pub fn lineage_of(&self, entity: EntityId) -> Result<Option<EntityLineage<EntityId>>, Error> {
        let Some(name) = self.name_of(entity)? else {
            return Ok(None);
        };
        let mut source = self;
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

    /// The name relation edge `edge` holds, when the audience sees the edge.
    pub fn relation_name_of(&self, edge: RelationEdge) -> Result<Option<RelationName>, Error> {
        if !self.edge_visible(edge)? {
            return Ok(None);
        }
        Ok(self
            .held_by(NameHolder::Relation(edge))?
            .map(PersistentName::minted))
    }

    /// What `held` names now, as the audience sees it. A name never born
    /// on the branch, or naming only what the audience may not see,
    /// refuses as [`Error::UnknownName`], exactly alike.
    pub fn resolve<K: NameKind>(
        &self,
        held: PersistentName<K>,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<K::Target>, Error> {
        let raw = resolve_raw(&mut &*self, K::TAG, held.id(), selection)?;
        typed::<K>(raw.ok_or(Error::UnknownName(held.id()))?)
    }

    /// A name of kind `K` from its 32 bytes, accepted only when the branch
    /// persisted its birth and the birth's inputs mint exactly these
    /// bytes, and the audience may see what it names. Raw bytes from
    /// anywhere else never become a name.
    pub fn verify_name<K: NameKind>(&self, bytes: [u8; 32]) -> Result<PersistentName<K>, Error> {
        self.verified(K::TAG, PersistentNameId::from_bytes(bytes))
            .map(PersistentName::minted)
    }

    fn verified(&self, kind: u8, name: PersistentNameId) -> Result<PersistentNameId, Error> {
        let mut source = self;
        let record = source.record(name)?.ok_or(Error::UnknownName(name))?;
        let shown = source.visible(&record)?;
        match record.kind == kind && record.is_born() && shown {
            true => Ok(name),
            false => Err(Error::UnknownName(name)),
        }
    }

    /// The members of `group` the audience may see, as live entities.
    pub fn group_members(&self, group: GroupName) -> Result<Vec<EntityId>, Error> {
        let mut source = self;
        let record = source.record(group.id())?;
        match record {
            Some(record) if record.kind == OfGroup::TAG => self.members_of(&record),
            _ => Err(Error::UnknownName(group.id())),
        }
    }
}
