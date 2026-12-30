//! Persistent names as an audience sees them. Only disclosed holders
//! appear in answers. A hidden live descendant can keep an exact lookup
//! ambiguous without revealing its identity or placement.

use worth_authz::RowRef;
use worth_id::EntityId;
use worth_value::PersistentNameId;

use super::ReadView;
use crate::naming::{
    disclosed, held, holder_disclosed, lineage_record, resolve_raw, resolve_selected, typed,
    EntityLineage, EntityName, GroupName, LineageSource, NameAudience, NameHolder, NameKind,
    NameRows, NameSelection, NameState, OfEntity, OfGroup, PersistentName, Record, RelationEdge,
    RelationName, ResolutionSelection, ResolvedName,
};
use crate::rows::{RowKey, StoredCell};
use crate::Error;

impl LineageSource for &ReadView {
    type Fault = Error;

    fn record(&mut self, name: PersistentNameId) -> Result<Option<Record>, Error> {
        lineage_record(&mut Viewed(self), name)
    }

    /// A live holder by what the audience sees now; a retired one by the
    /// scopes it was last placed in, so a name never outlives the
    /// disclosure of what it named. A group, live or retired, by the
    /// members the audience sees now.
    fn visible(&mut self, record: &Record) -> Result<bool, Error> {
        disclosed(&mut Viewed(self), record)
    }
}

/// A read view's audience over its own snapshot.
struct Viewed<'v>(&'v ReadView);

impl NameRows for Viewed<'_> {
    fn row(&mut self, key: &RowKey) -> Result<Option<StoredCell>, Error> {
        (&mut self.0.rows()).row(key)
    }
}

impl NameAudience for Viewed<'_> {
    fn sees(&mut self, row: RowRef, _: bool) -> Result<bool, Error> {
        self.0.may_see(row.entity(), row.scope())
    }
}

impl ReadView {
    /// The live holders of a group's members the audience sees.
    fn members_of(&self, group: &Record) -> Result<Vec<EntityId>, Error> {
        let mut visible = Vec::new();
        for member in &group.members {
            let Some(record) = lineage_record(&mut Viewed(self), *member)? else {
                continue;
            };
            if let NameState::Live {
                holder: NameHolder::Entity(entity),
            } = record.state
                && holder_disclosed(&mut Viewed(self), &record)?
            {
                visible.push(entity);
            }
        }
        visible.sort_unstable();
        Ok(visible)
    }

    /// The live name `holder` holds, if the audience may see it.
    fn held_by(&self, holder: NameHolder) -> Result<Option<PersistentNameId>, Error> {
        let mut view = Viewed(self);
        let Some(name) = held(&mut view, holder)? else {
            return Ok(None);
        };
        let Some(record) = lineage_record(&mut view, name)? else {
            return Ok(None);
        };
        Ok(holder_disclosed(&mut view, &record)?.then_some(name))
    }

    /// The name `entity` holds; `None` when it holds none or the audience
    /// may not see it.
    pub fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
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
        EntityLineage::visible(&mut source, entity, name)
    }

    /// The name relation edge `edge` holds, when the audience sees the edge.
    pub fn relation_name_of(&self, edge: RelationEdge) -> Result<Option<RelationName>, Error> {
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
        match record.verifies(kind, name) && shown {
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

/// Only disclosed holders cross the producer's read-set gate.
struct Admitted<'a, E> {
    view: &'a ReadView,
    admit: &'a dyn Fn(EntityId) -> Result<(), E>,
}

impl<E: From<Error>> LineageSource for Admitted<'_, E> {
    type Fault = E;

    fn record(&mut self, name: PersistentNameId) -> Result<Option<Record>, E> {
        let record = self.view.record(name)?;
        if let Some(found) = &record
            && let NameHolder::Entity(id) = found.state.holder()
            && self.view.visible(found)?
        {
            (self.admit)(id)?;
        }
        Ok(record)
    }

    fn visible(&mut self, record: &Record) -> Result<bool, E> {
        Ok(self.view.visible(record)?)
    }
}

impl ReadView {
    /// Resolve with the host producer's declared holder gate.
    pub fn resolve_admitting<E: From<Error>>(
        &self,
        held: PersistentNameId,
        selection: NameSelection<'_>,
        admit: &dyn Fn(EntityId) -> Result<(), E>,
    ) -> Result<ResolvedName<EntityId>, E> {
        let mut source = Admitted { view: self, admit };
        let raw = resolve_raw(&mut source, OfEntity::TAG, held, selection)?;
        Ok(typed::<OfEntity>(raw.ok_or(Error::UnknownName(held))?)?)
    }

    /// Compare only the disclosed answers. Missing and withheld names
    /// both resolve to None before the public UnknownName conversion.
    pub fn same_resolution(
        &self,
        other: &Self,
        name: PersistentNameId,
        selection: &ResolutionSelection,
    ) -> Result<bool, Error> {
        let answer = |mut view: &Self| {
            resolve_selected(&mut view, OfEntity::TAG, name, selection)?
                .map(typed::<OfEntity>)
                .transpose()
        };
        Ok(answer(self)? == answer(other)?)
    }
}

impl ReadView {
    /// The disclosed live name must belong to this scheme and row life.
    pub fn named(&self, id: EntityId, scheme: u32) -> Result<PersistentNameId, Error> {
        let held = self.name_of(id)?.ok_or(Error::UnknownEntity(id))?;
        let record =
            lineage_record(&mut Viewed(self), held.id())?.ok_or(Error::UnknownEntity(id))?;
        if record.scheme != scheme
            || self.schema().scheme(scheme)?.entity_table() != Some(id.table())
        {
            return Err(Error::UnknownEntity(id));
        }
        Ok(held.id())
    }

    /// Visible broken picks, in schema table, entity and field order.
    pub fn broken_references(
        &self,
        gate: worth_authz::GateId,
        owner: EntityId,
    ) -> Result<Vec<(EntityId, crate::StandingField)>, Error> {
        if !self.exists(owner)? {
            return Err(Error::UnknownEntity(owner));
        }
        let fields = self.schema().references(gate)?;
        let hits = self
            .indexes()
            .broken(self.schema(), fields, Some(owner), None)?;
        let mut shown = Vec::new();
        for (id, field) in hits {
            if !self
                .disclose(|access| self.pick_disclosed(self.rows(), access, id, field.source))?
            {
                continue;
            }
            if let Some((_, cells)) = self.fields(id, &[field.source, field.standing])?
                && cells.into_iter().all(|cell| cell.present().is_some())
            {
                shown.push((id, field));
            }
        }
        Ok(shown)
    }
}

impl ReadView {
    /// A public projection releases only its declared value. Reading a
    /// durable pick still requires current sight of the linked class.
    pub(super) fn pick_disclosed(
        &self,
        rows: &crate::rows::RowSpace,
        disclosure: &worth_authz::Disclosure<'_>,
        id: EntityId,
        aspect: worth_id::SchemaAspectId,
    ) -> Result<bool, Error> {
        let Some(link) = self.schema().pick_link(aspect) else {
            return Ok(true);
        };
        let Some(owner) = rows.pick_owner(id, link)? else {
            return Ok(false);
        };
        let Some(place) = rows.placement(owner)? else {
            return Ok(false);
        };
        Ok(matches!(
            Self::disclose_placement(owner, place, disclosure)?,
            super::lookup::DisclosedLookup::Visible(_)
        ))
    }
}
