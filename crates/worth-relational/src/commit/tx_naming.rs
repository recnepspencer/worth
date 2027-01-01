//! A transaction's persistent-naming operations: batches in verified mint
//! order, named entity creation under the three-way re-minting law, and
//! group naming. Every operation reads and writes branch rows through the
//! tracked draft, so the fence re-proves what it relied on, and records
//! the lineage posture the commit settles.

use std::collections::BTreeSet;

use worth_authz::Ability;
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
        let audience = self.authority.disclosure_audience();
        let schema = &self.schema;
        let mut visible = Tx::naming_visibility(&mut self.home, schema.policy());
        apply(&mut Naming {
            schema,
            rows: &mut self.rows,
            clock,
            checks: &mut self.postures,
            audience,
            authored_edge: &mut |edge| super::tx_graph::authored_edge(&mut self.edges, edge.into()),
            visible: &mut visible,
            observes_retired: &|id, name| match &self.previewer {
                Some(sees) => sees(id, crate::constraints::Observation::Retired(name)),
                None => Ok(true),
            },
        })
    }

    fn collect_names(
        &mut self,
        entity: EntityId,
        names: &mut BTreeSet<worth_value::PersistentNameId>,
    ) -> Result<(), Error> {
        let edges = incident(&mut self.rows, entity)?;
        let holders = edges
            .into_iter()
            .map(|edge| NameHolder::Relation(RelationEdge::new(edge.kind, edge.from, edge.to)));
        for holder in std::iter::once(NameHolder::Entity(entity)).chain(holders) {
            names.extend(held_by(&mut self.rows, holder)?);
        }
        Ok(())
    }

    pub(super) fn refresh_holder_scopes(&mut self, entity: EntityId) -> Result<(), Error> {
        let mut names = BTreeSet::new();
        self.collect_names(entity, &mut names)?;
        self.refresh_names(names)
    }

    fn refresh_names(
        &mut self,
        names: BTreeSet<worth_value::PersistentNameId>,
    ) -> Result<(), Error> {
        self.with_naming(|naming| {
            for name in names {
                let record = naming.record(name)?;
                naming.write(&record)?;
            }
            Ok(())
        })
    }

    /// Refreshes the lineage gates every row the transaction wrote can
    /// move, before any settlement reads them, whether or not the program
    /// declares an output: a gate is kept for every program its branch may
    /// later run.
    pub(super) fn refresh_written_gates(&mut self) -> Result<(), Error> {
        let written = self.rows.written();
        crate::naming::refresh_gates(&self.schema, &mut self.rows, &written)
    }

    /// Refreshes the lineage gates the rows this stage wrote can move, in
    /// the stage, so the gates wake their readers with its other writes.
    pub(super) fn refresh_stage_gates(&mut self) -> Result<(), Error> {
        let staged = self.rows.staged();
        crate::naming::refresh_gates(&self.schema, &mut self.rows, &staged)
    }

    /// Refreshes the recorded scopes without changing the name or lineage.
    /// A merge can bring a placement and its name from different parents.
    /// For admission, track the lineage keys written for the first time here.
    pub(super) fn refresh_scopes(
        &mut self,
        changes: &[RowChange],
        track: bool,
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
                self.collect_names(entity, &mut names)?;
            }
        }
        // An attempted preserve can leave the record unchanged. It still
        // needs holder authority, so exclude every attempted write.
        let mut refreshed = BTreeSet::new();
        if track && !names.is_empty() {
            refreshed.extend(names.iter().copied().map(crate::naming::lineage_key));
            for key in self.rows.written() {
                refreshed.remove(&key);
            }
        }
        self.refresh_names(names)?;
        Ok(refreshed)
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

    /// Split one live entity name under its declared typed rule. Read the
    /// parent's authority before exposing anything about its lineage.
    pub fn split_entity<D: WorthBinaryValue + Eq>(
        &mut self,
        parent: EntityName,
        scheme: u32,
        role: u16,
        parts: &[(&D, EntityId)],
    ) -> Result<Vec<EntityName>, Error> {
        let holders: Vec<_> = parts.iter().map(|&(_, entity)| entity).collect();
        let record = self.splitting(parent, scheme, &holders)?;
        let names = self.with_naming(|naming| naming.split_entity(record, role, parts))?;
        Ok(names.into_iter().map(PersistentName::minted).collect())
    }

    /// The record of a name the actor may split over `parts`.
    fn splitting(
        &mut self,
        parent: EntityName,
        scheme: u32,
        parts: &[EntityId],
    ) -> Result<Record, Error> {
        let record = self.with_naming(|naming| naming.disclosed(parent.id()))?;
        let unknown = Error::UnknownName(parent.id());
        let NameState::Live {
            holder: NameHolder::Entity(owner),
        } = record.state
        else {
            return Err(unknown);
        };
        if self.schema.disclosed_output(owner.table())
            || record.kind != OfEntity::TAG
            || record.scheme != scheme
            || self.schema.scheme(scheme)?.entity_table() != Some(owner.table())
            || !self.naming_writer(owner)?
            || crate::naming::held_by(&mut self.rows, record.state.holder())? != Some(parent.id())
        {
            return Err(unknown);
        }
        for &entity in parts {
            if entity.table() != owner.table() || !self.naming_writer(entity)? {
                return Err(Error::UnknownEntity(entity));
            }
            self.with_naming(|naming| naming.require_holder(NameHolder::Entity(entity)))?;
        }
        Ok(record)
    }

    /// New placements have no committed audience yet. Their creation,
    /// like every holder-index change, is authorized at seal.
    fn naming_writer(&mut self, entity: EntityId) -> Result<bool, Error> {
        Ok(self.exists(entity)?
            && (self.authority.disclosure_audience().is_none()
                || self
                    .rows
                    .get_committed(&crate::rows::directory_key(entity))?
                    .is_none()
                || self.permits(Ability::Write, entity)?))
    }

    /// The lineage of `name` on this branch as this action sees it.
    pub fn lineage<K: NameKind>(&mut self, name: PersistentName<K>) -> Result<Lineage<K>, Error> {
        let record = self.with_naming(|naming| naming.disclosed(name.id()))?;
        if record.kind != K::TAG {
            return Err(Error::UnknownName(name.id()));
        }
        Ok(Lineage::new(record))
    }

    /// Creates an entity of `table` named by `spec`. A name retired by an
    /// earlier commit comes back on the exact entity id it recorded, so
    /// every reference to that id holds again; a name retired earlier in
    /// this commit continues on a new entity; a live name refuses as
    /// [`Error::DuplicateBirth`], and so does any name whose holder the
    /// actor may not see, live or retired, without naming that holder.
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
        if self.schema.disclosed_output(entity.table()) {
            return Err(Error::Naming("producer-owned name"));
        }
        if self.schema.scheme(spec.scheme)?.entity_table().is_some()
            && !self.naming_writer(entity)?
        {
            return Err(Error::UnknownEntity(entity));
        }
        let holder = NameHolder::Entity(entity);
        let (name, born) = self.with_naming(|naming| {
            naming.require_holder(holder)?;
            birth(naming, OfEntity::TAG, spec, holder)
        })?;
        Ok((PersistentName::minted(name), born))
    }

    /// The entity a name `spec` mints recorded, when an earlier commit
    /// retired it: the id a re-creation restores.
    pub(super) fn retired_holder(&mut self, spec: &NameSpec) -> Result<Option<EntityId>, Error> {
        self.retired_entity(crate::naming::grammar_of(OfEntity::TAG, spec).mint())
    }

    pub(super) fn retired_entity(
        &mut self,
        name: worth_value::PersistentNameId,
    ) -> Result<Option<EntityId>, Error> {
        let Some(cell) = self.rows.get_committed(&crate::naming::lineage_key(name))? else {
            return Ok(None);
        };
        self.with_naming(|n| {
            let current = n.record(name)?;
            // The birth that follows refuses a hidden name as it refuses
            // any other taken one.
            if !n.is_disclosed(&current)? {
                return Ok(None);
            }
            Ok(match Record::decode(&cell)?.state {
                NameState::Retired {
                    last_holder: NameHolder::Entity(id),
                } if !current.state.is_live() && (n.observes_retired)(id, name)? => Some(id),
                NameState::Live { .. } | NameState::Retired { .. } => None,
            })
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

impl Tx {
    /// Read through the draft holder index, including births in this action.
    pub fn named(
        &mut self,
        id: EntityId,
        scheme: u32,
    ) -> Result<worth_value::PersistentNameId, Error> {
        let name =
            held_by(&mut self.rows, NameHolder::Entity(id))?.ok_or(Error::UnknownEntity(id))?;
        if self.schema.scheme(scheme)?.entity_table() != Some(id.table())
            || self.with_naming(|n| n.disclosed(name))?.scheme != scheme
        {
            return Err(Error::UnknownEntity(id));
        }
        Ok(name)
    }
}

impl super::FieldWrites<'_> {
    /// Recheck the exact live holder, including the owner's native edge,
    /// on assignment. A previously issued handle is never write authority.
    pub fn admits_pick(
        &mut self,
        name: worth_value::PersistentNameId,
        scheme: u32,
        owner: EntityId,
    ) -> Result<bool, Error> {
        let tx = &mut self.tx;
        let Some(record) = crate::naming::lineage_record(&mut tx.rows, name)? else {
            return Ok(false);
        };
        let NameState::Live {
            holder: NameHolder::Entity(id),
        } = record.state
        else {
            return Ok(false);
        };
        if record.scheme != scheme
            || tx.schema.scheme(scheme)?.entity_table() != Some(id.table())
            || !tx.with_naming(|n| n.is_disclosed(&record))?
        {
            return Ok(false);
        }
        match tx.schema.classes().child(id.table()) {
            Some(class) => Ok(tx
                .rows
                .get(&crate::rows::out_key(id, class.via, owner))?
                .is_some()),
            None => Ok(id == owner),
        }
    }
}

impl crate::naming::LineageSource for Naming<'_> {
    type Fault = Error;
    fn record(&mut self, name: worth_value::PersistentNameId) -> Result<Option<Record>, Error> {
        self.read(name)
    }
    fn visible(&mut self, record: &Record) -> Result<bool, Error> {
        self.is_disclosed(record)
    }
}

impl Tx {
    /// Resolve against the tracked draft, so a concurrent split or merge
    /// invalidates the choice before publication.
    pub fn repair_candidate(
        &mut self,
        name: worth_value::PersistentNameId,
        candidate: EntityId,
        scheme: u32,
    ) -> Result<worth_value::PersistentNameId, Error> {
        use crate::naming::{resolve_raw, typed, NameSelection, ResolvedName};
        self.with_naming(|source| {
            let raw = resolve_raw(source, OfEntity::TAG, name, NameSelection::Exact)?
                .ok_or(Error::UnknownName(name))?;
            if !matches!(typed::<OfEntity>(raw)?, ResolvedName::Ambiguous { candidates }
                if candidates.len() >= 2 && candidates.contains(&candidate))
            {
                return Err(Error::Naming("repair requires a disclosed split candidate"));
            }
            Ok(())
        })?;
        self.named(candidate, scheme)
    }
}
