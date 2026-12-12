//! A transaction's persistent-naming operations: batches in verified mint
//! order, named entity creation under the three-way re-minting law, and
//! group naming. Every operation reads and writes branch rows through the
//! tracked draft, so the fence re-proves what it relied on, and records
//! the lineage posture the commit settles.

use std::collections::BTreeSet;

use worth_authz::{Ability, Authorizer, Disclosure, RowRef, RowShape};
use worth_id::{EntityId, ScopeKey, TableId};
use worth_value::WorthBinaryValue;

use super::tx::Tx;
use crate::naming::{
    birth, held_by, is_lineage_row, Birth, EntityName, GroupName, GroupPart, Lineage, NameHolder,
    NameKind, NameSpec, NameState, Naming, NamingBatch, OfEntity, PersistentName, Record,
    RelationEdge,
};
use crate::rows::{incident, RowChange, RowKey};
use crate::Error;

impl Tx {
    pub(super) fn with_naming<T>(
        &mut self,
        apply: impl FnOnce(&mut Naming<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let clock = self.commit_clock()?;
        let audience = self.actor.or(self.observer);
        let schema = &self.schema;
        let mut visible = |rows: &mut crate::rows::Draft, reader, row: RowRef| {
            super::authorized::committed_facts(&mut self.home, rows, |facts| {
                let access = Authorizer::new(facts, schema.policy()).access(reader)?;
                Ok(Disclosure::at_head(access)
                    .row(row, &RowShape::new([]))?
                    .is_visible())
            })?
        };
        apply(&mut Naming {
            schema,
            rows: &mut self.rows,
            clock,
            checks: &mut self.postures,
            audience,
            authored_edge: &mut |edge| super::tx_graph::authored_edge(&mut self.edges, edge.into()),
            visible: &mut visible,
        })
    }

    /// Refreshes the recorded scopes without changing the name or lineage.
    /// A merge can bring a placement and its name from different parents.
    /// For an actor, return the lineage keys written for the first time here.
    pub(crate) fn refresh_scopes(
        &mut self,
        changes: &[RowChange],
    ) -> Result<BTreeSet<RowKey>, Error> {
        let mut names = BTreeSet::new();
        for change in changes {
            if is_lineage_row(&change.key)
                && let Some(after) = &change.after
            {
                let record = Record::decode(after)?;
                if record.state.is_live() {
                    names.insert(record.name);
                }
            }
            if let Some((old, new)) = change.relocation()?
                && old.scope != new.scope
            {
                let entity = change.key.entity();
                let edges = incident(&mut self.rows, entity)?;
                let holders = edges.into_iter().map(|edge| {
                    NameHolder::Relation(RelationEdge::new(edge.kind, edge.from, edge.to))
                });
                for holder in std::iter::once(NameHolder::Entity(entity)).chain(holders) {
                    names.extend(held_by(&mut self.rows, holder)?);
                }
            }
        }
        // An attempted preserve can leave the record unchanged. It still
        // needs holder authority, so exclude every attempted write.
        let mut refreshed = BTreeSet::new();
        if self.actor.is_some() && !names.is_empty() {
            refreshed.extend(names.iter().copied().map(crate::naming::lineage_key));
            for key in self.rows.written() {
                refreshed.remove(&key);
            }
        }
        self.with_naming(|naming| {
            for name in names {
                let record = naming.record(name)?;
                naming.write(&record)?;
            }
            Ok(refreshed)
        })
    }

    /// Applies a naming batch in its verified mint order; answers each
    /// operation's output names.
    pub fn name<K: NameKind>(
        &mut self,
        batch: &NamingBatch<K>,
    ) -> Result<Vec<Vec<PersistentName<K>>>, Error> {
        let outputs = self.with_naming(|naming| batch.apply(naming))?;
        Ok(outputs
            .into_iter()
            .map(|names| names.into_iter().map(PersistentName::minted).collect())
            .collect())
    }

    /// Read the current entity holder index through the tracked draft.
    pub fn name_of(&mut self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        Ok(held_by(&mut self.rows, NameHolder::Entity(entity))?.map(PersistentName::minted))
    }

    /// Split one live entity name under its declared typed rule. Read the
    /// parent's authority before exposing anything about its lineage.
    pub fn split_entity<D: WorthBinaryValue + Eq>(
        &mut self,
        parent: EntityName,
        scheme: u32,
        role: u16,
        parts: &[(&D, EntityId)],
    ) -> Result<Vec<EntityName>, Error> {
        let record = self.with_naming(|naming| naming.record(parent.id()))?;
        let unknown = Error::UnknownName(parent.id());
        let NameState::Live {
            holder: NameHolder::Entity(owner),
        } = record.state
        else {
            return Err(unknown);
        };
        if record.kind != OfEntity::TAG
            || record.scheme != scheme
            || self.schema.scheme(scheme)?.entity_table() != Some(owner.table())
            || !self.naming_writer(owner)?
            || crate::naming::held_by(&mut self.rows, record.state.holder())? != Some(parent.id())
        {
            return Err(unknown);
        }
        for &(_, entity) in parts {
            if entity.table() != owner.table() || !self.naming_writer(entity)? {
                return Err(Error::UnknownEntity(entity));
            }
        }
        let names = self.with_naming(|naming| naming.split_entity(record, role, parts))?;
        Ok(names.into_iter().map(PersistentName::minted).collect())
    }

    /// New placements have no committed audience yet. Their creation,
    /// like every holder-index change, is authorized at seal.
    fn naming_writer(&mut self, entity: EntityId) -> Result<bool, Error> {
        Ok(self.exists(entity)?
            && ((self.actor.is_none() && self.observer.is_none())
                || self
                    .rows
                    .get_committed(&crate::rows::directory_key(entity))?
                    .is_none()
                || (self.governed.graph.is_some()
                    && self.previewer.is_some()
                    && self.visible(entity)?)
                || self.permits(Ability::Write, entity)?))
    }

    /// The lineage of `name` on this branch as this action sees it.
    pub fn lineage<K: NameKind>(&mut self, name: PersistentName<K>) -> Result<Lineage<K>, Error> {
        let record = self.with_naming(|naming| naming.record(name.id()))?;
        if record.kind != K::TAG {
            return Err(Error::UnknownName(name.id()));
        }
        Ok(Lineage::new(record))
    }

    /// Creates an entity of `table` named by `spec`. A name retired by an
    /// earlier commit comes back on the exact entity id it recorded, so
    /// every reference to that id holds again; a name retired earlier in
    /// this commit continues on a new entity; a live name refuses as
    /// [`Error::DuplicateBirth`] only when the actor can see its holder.
    pub fn create_named(
        &mut self,
        table: TableId,
        cluster: u64,
        scope: ScopeKey,
        spec: &NameSpec,
    ) -> Result<(EntityId, EntityName, Birth), Error> {
        let restored = self.retired_holder(spec)?;
        let entity = match restored {
            Some(entity) if entity.table() == table => {
                self.insert(entity, cluster, scope)?;
                entity
            }
            Some(_) => return Err(Error::Naming("a restored name keeps its table")),
            None => self.create(table, cluster, scope)?,
        };
        let (name, birth) = self.name_entity(entity, spec)?;
        Ok((entity, name, birth))
    }

    /// Names an existing entity by `spec`.
    pub fn name_entity(
        &mut self,
        entity: EntityId,
        spec: &NameSpec,
    ) -> Result<(EntityName, Birth), Error> {
        if self.schema.scheme(spec.scheme)?.entity_table().is_some()
            && !self.naming_writer(entity)?
        {
            return Err(Error::UnknownEntity(entity));
        }
        let (name, born) = self
            .with_naming(|naming| birth(naming, OfEntity::TAG, spec, NameHolder::Entity(entity)))?;
        Ok((PersistentName::minted(name), born))
    }

    /// The entity a name `spec` mints recorded, when an earlier commit
    /// retired it: the id a re-creation restores.
    fn retired_holder(&mut self, spec: &NameSpec) -> Result<Option<EntityId>, Error> {
        let name = Naming::born(
            &crate::naming::grammar_of(OfEntity::TAG, spec),
            NameHolder::Group,
        )
        .name;
        let committed = self.rows.get_committed(&crate::naming::lineage_key(name))?;
        Ok(match committed {
            Some(cell) => {
                let record = crate::naming::Record::decode(&cell)?;
                let current = self.with_naming(|naming| {
                    let current = naming.record(name)?;
                    naming.require_disclosed(&current)?;
                    Ok(current)
                })?;
                match (record.state, current.state.is_live()) {
                    (
                        NameState::Retired {
                            last_holder: NameHolder::Entity(entity),
                        },
                        false,
                    ) => Some(entity),
                    _ => None,
                }
            }
            None => None,
        })
    }

    /// Births the group `spec` names over `members`.
    pub fn name_group(
        &mut self,
        spec: &NameSpec,
        members: &[EntityName],
    ) -> Result<(GroupName, Birth), Error> {
        let (name, birth) = self.with_naming(|naming| naming.name_group(spec, members))?;
        Ok((PersistentName::minted(name), birth))
    }

    /// Regroups the members of `groups` into `parts`; answers each part's
    /// group, continuing old identities as each group's scheme rules.
    pub fn regroup(
        &mut self,
        groups: &[GroupName],
        parts: &[GroupPart],
    ) -> Result<Vec<GroupName>, Error> {
        let groups: Vec<_> = groups.iter().map(|group| group.id()).collect();
        let names = self.with_naming(|naming| naming.regroup(&groups, parts))?;
        Ok(names.into_iter().map(PersistentName::minted).collect())
    }

    /// Retires a group; a later birth of the same inputs revives it.
    pub fn dissolve_group(&mut self, group: GroupName) -> Result<(), Error> {
        self.with_naming(|naming| naming.dissolve_group(group.id()))
    }
}
