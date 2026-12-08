//! One archived commit's change, staged again under identities of this Home.
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::{AspectKey, AspectValue, FieldKey};
use worth_relational::facade::durability::{
    RelationalAuthoredAspect as Aspect, RelationalAuthoredFate as Fate, RelationalAuthoredRecord,
};
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{
    CreateIntent, CreatedEntityRef, EntityReference, EntitySpec, RecordRef, RelationSpec,
    UpdateRelationEndpointsIntent, WorkerIntentBatch,
};

use super::archive_change::{unportable, WorthQueryUnportableSource as Unportable};
use super::intents::{patch, MergeIntents};
use super::policies::FieldRef;
use super::records::{reference_to, referenced, rename_references, CommitRecords, Fields};
use super::settlement::CreatedRecords;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;

/// The records of this Home that stand for those an archive's Home created.
/// Every other identity is of the shared base, and names one record in both.
#[derive(Debug, Default)]
pub struct WorthQueryImportedRecords {
    entities: BTreeMap<EntityId, EntityId>,
    issued: BTreeMap<EntityId, EntityId>,
    relations: BTreeMap<RelationId, RelationId>,
    issued_relations: BTreeSet<RelationId>,
}

impl WorthQueryImportedRecords {
    pub(super) fn entity(&self, archived: EntityId) -> EntityId {
        self.entities.get(&archived).copied().unwrap_or(archived)
    }

    /// Whether `archived` names a record of the shared base or one created here
    /// for it. An equal number this Home issued to another record does not.
    fn names(&self, archived: EntityId) -> bool {
        self.entities.contains_key(&archived) || !self.issued.contains_key(&archived)
    }

    fn names_relation(&self, archived: RelationId) -> bool {
        self.relations.contains_key(&archived) || !self.issued_relations.contains(&archived)
    }

    pub(super) fn relation(&self, archived: RelationId) -> RelationId {
        self.relations.get(&archived).copied().unwrap_or(archived)
    }

    /// The archived identity of a record this Home created for it.
    pub(super) fn archived(&self, imported: EntityId) -> EntityId {
        self.issued.get(&imported).copied().unwrap_or(imported)
    }

    /// `value` as the archive's Home names what it refers to.
    pub(super) fn archived_value<'v>(&self, value: &'v AspectValue) -> Cow<'v, AspectValue> {
        let Some(archived) = referenced(value).map(|held| self.archived(held)) else {
            return Cow::Borrowed(value);
        };
        Cow::Owned(AspectValue::EntityRef(reference_to(archived)))
    }

    /// Learn the identities a publication assigned. One it did not name is a
    /// publication this Home cannot read back.
    pub(super) fn learn(
        &mut self,
        change: &[RelationalAuthoredRecord],
        created: &CreatedRecords,
    ) -> Result<(), Denial> {
        for one in change.iter().filter(|one| one.fate == Fate::Created) {
            let key = creation_key(&one.record);
            match &one.record {
                RecordRef::Entity(id) if !self.entities.contains_key(id) => {
                    let assigned = created.entities.get(&key).ok_or(Denial::Unsettled)?;
                    self.entities.insert(*id, *assigned);
                    self.issued.insert(*assigned, *id);
                }
                RecordRef::Relation(id) if !self.relations.contains_key(id) => {
                    let assigned = created.relations.get(&key).ok_or(Denial::Unsettled)?;
                    self.relations.insert(*id, *assigned);
                    self.issued_relations.insert(*assigned);
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn creation_key(record: &RecordRef) -> String {
    let (class, partition, slot, generation) = match record {
        RecordRef::Entity(id) => ('e', id.partition_id, id.local_slot, id.generation),
        RecordRef::Relation(id) => ('r', id.partition_id, id.local_slot, id.generation),
    };
    format!(
        "imported:{class}:{}:{}:{}",
        partition.0, slot.0, generation.0
    )
}

/// The batch that makes `change` of the records `held` has. A record created
/// here gets an identity this Home issues: no identity another Home issued is
/// ever claimed. A merge inside the archive creates again what its other side
/// already created, and carries that identity.
pub(super) fn author(
    records: &WorthQueryImportedRecords,
    (held, merged): (&CommitRecords<'_>, Option<&CommitRecords<'_>>),
    layout: &WorthQueryPrimaryGraphLayout,
    change: &[RelationalAuthoredRecord],
) -> Result<Option<WorkerIntentBatch>, Denial> {
    let created = change
        .iter()
        .filter(|one| one.fate == Fate::Created)
        .filter_map(|one| match one.record {
            RecordRef::Entity(id) => Some(id),
            RecordRef::Relation(_) => None,
        })
        .collect();
    let mut authoring = Authoring {
        records,
        layout,
        held,
        merged,
        created,
        births: BTreeMap::new(),
        intents: MergeIntents::default(),
    };
    for one in change {
        if let (RecordRef::Entity(id), Fate::Created) = (&one.record, one.fate) {
            authoring.create_entity(*id, one)?;
        }
    }
    for one in change {
        match (&one.record, one.fate) {
            (RecordRef::Entity(_), Fate::Created) => {}
            (RecordRef::Entity(id), Fate::Updated) => authoring.update_entity(*id, one)?,
            (RecordRef::Entity(id), Fate::Removed) => {
                authoring.intents.delete_entity(records.entity(*id));
            }
            (RecordRef::Relation(id), _) => authoring.relation(*id, one)?,
        }
    }
    Ok(authoring.intents.into_batch())
}

struct Authoring<'a, 'held> {
    records: &'a WorthQueryImportedRecords,
    held: &'a CommitRecords<'held>,
    layout: &'a WorthQueryPrimaryGraphLayout,
    merged: Option<&'a CommitRecords<'held>>,
    /// Entities this change creates, by their archived identities.
    created: BTreeSet<EntityId>,
    births: BTreeMap<EntityId, CreatedEntityRef>,
    intents: MergeIntents,
}

impl Authoring<'_, '_> {
    fn create_entity(
        &mut self,
        id: EntityId,
        one: &RelationalAuthoredRecord,
    ) -> Result<(), Denial> {
        let carried = match self.merged {
            Some(merged) if self.records.names(id) => {
                merged.entity(self.records.entity(id))?.map(|held| held.id)
            }
            _ => None,
        };
        let client_key = match carried {
            Some(held) => ClientKey::carried(&RecordRef::Entity(held)),
            None => ClientKey::raw(creation_key(&one.record)),
        };
        let reference = CreatedEntityRef {
            partition_id: id.partition_id,
            kind_id: one.kind,
            client_key: client_key.clone(),
        };
        self.births.insert(id, reference);
        let fields = self.created_fields(one)?;
        if fields
            .keys()
            .any(|field| super::secret_projection::is_secret(self.layout, one.kind, field))
        {
            return Err(Denial::NotAdmissible);
        }
        self.intents
            .create_imported(CreateIntent::Entity(EntitySpec {
                partition_id: id.partition_id,
                kind_id: one.kind,
                client_key,
                fields: patch(&fields),
            }));
        Ok(())
    }

    fn update_entity(
        &mut self,
        id: EntityId,
        one: &RelationalAuthoredRecord,
    ) -> Result<(), Denial> {
        let held = self
            .held
            .entity(self.records.entity(id))?
            .ok_or(Denial::RecordUnreadable)?;
        let mut changes = BTreeMap::new();
        for (aspect, authored) in &one.aspects {
            self.aspect_changes(aspect, authored, &held.fields, &mut changes)?;
        }
        if changes
            .keys()
            .any(|field| super::secret_projection::is_secret(self.layout, held.kind, field))
        {
            return Err(Denial::NotAdmissible);
        }
        self.intents.update_entity(&held, &changes);
        Ok(())
    }

    fn relation(&mut self, id: RelationId, one: &RelationalAuthoredRecord) -> Result<(), Denial> {
        let local = self.records.relation(id);
        if one.fate == Fate::Created {
            return self.create_relation(id, one);
        }
        let held = self.held.relation(local)?.ok_or(Denial::RecordUnreadable)?;
        if one.fate == Fate::Removed {
            self.intents.delete_relation(&held);
            return Ok(());
        }
        self.retarget_relation(&held, one)?;
        self.rewrite_relation_payload(&held, one)
    }

    fn retarget_relation(
        &mut self,
        held: &super::records::RelationState,
        one: &RelationalAuthoredRecord,
    ) -> Result<(), Denial> {
        let mut moved = one.endpoints.iter().filter(|(from, to)| {
            (self.records.entity(*from), self.records.entity(*to)) != (held.from, held.to)
        });
        if let Some(&(from, to)) = moved.next() {
            if moved.next().is_some() {
                return Err(Denial::RecordUnreadable);
            }
            self.intents
                .retarget_imported(UpdateRelationEndpointsIntent {
                    relation_id: held.id,
                    kind_id: held.kind,
                    source: self.endpoint(from),
                    target: self.endpoint(to),
                });
        }
        Ok(())
    }

    fn rewrite_relation_payload(
        &mut self,
        held: &super::records::RelationState,
        one: &RelationalAuthoredRecord,
    ) -> Result<(), Denial> {
        if one.aspects.is_empty() {
            return Ok(());
        }
        let mut fields = held.fields.clone();
        let mut changes = BTreeMap::new();
        let mut aspects = BTreeSet::new();
        for (aspect, authored) in &one.aspects {
            aspects.insert(aspect.clone());
            self.aspect_changes(aspect, authored, &held.fields, &mut changes)?;
        }
        for (field, value) in changes {
            match value {
                Some(value) => {
                    fields.insert(field, value);
                }
                None => {
                    fields.remove(&field);
                }
            }
        }
        let name = super::describe::relation_name(self.layout, held.kind);
        let patch =
            super::relation_payload::portable_relation_patch(self.layout, &name, &fields, aspects)?;
        self.intents.update_relation_payload(held.id, patch);
        Ok(())
    }

    fn create_relation(
        &mut self,
        archived: RelationId,
        one: &RelationalAuthoredRecord,
    ) -> Result<(), Denial> {
        let local = self.records.relation(archived);
        let carried = match self.merged {
            Some(merged) if self.records.names_relation(archived) => {
                merged.relation(local)?.map(|held| held.id)
            }
            _ => None,
        };
        let client_key = match carried {
            Some(held) => ClientKey::carried(&RecordRef::Relation(held)),
            None => ClientKey::raw(creation_key(&one.record)),
        };
        let [(from, to)] = one.endpoints[..] else {
            return Err(Denial::RecordUnreadable);
        };
        let fields = self.created_fields(one)?;
        self.intents
            .create_imported(CreateIntent::Relation(RelationSpec {
                partition_id: archived.partition_id,
                kind_id: one.kind,
                client_key,
                source: self.endpoint(from),
                target: self.endpoint(to),
                fields: patch(&fields),
            }));
        Ok(())
    }

    fn endpoint(&self, archived: EntityId) -> EntityReference {
        match self.births.get(&archived) {
            Some(birth) => EntityReference::Created(birth.clone()),
            None => EntityReference::Existing(self.records.entity(archived)),
        }
    }

    fn created_fields(&self, one: &RelationalAuthoredRecord) -> Result<Fields, Denial> {
        let mut changes = BTreeMap::new();
        for (aspect, authored) in &one.aspects {
            self.aspect_changes(aspect, authored, &Fields::new(), &mut changes)?;
        }
        Ok(changes
            .into_iter()
            .filter_map(|(field, value)| Some((field, value?)))
            .collect())
    }

    /// What `authored` makes of one aspect's fields, its references renamed.
    fn aspect_changes(
        &self,
        aspect: &AspectKey,
        authored: &Aspect,
        held: &Fields,
        changes: &mut BTreeMap<FieldRef, Option<AspectValue>>,
    ) -> Result<(), Denial> {
        let field = |field: &FieldKey| FieldRef {
            aspect: aspect.clone(),
            field: field.clone(),
        };
        let (sets, clears): (&[_], Vec<FieldRef>) = match authored {
            Aspect::Whole(sets) => (sets, Self::held_of(aspect, held)),
            Aspect::Cleared => (&[], Self::held_of(aspect, held)),
            Aspect::Edited { sets, clears } => (sets, clears.iter().map(field).collect()),
        };
        changes.extend(clears.into_iter().map(|field| (field, None)));
        let mut set: Fields = sets
            .iter()
            .map(|(key, value)| (field(key), value.clone()))
            .collect();
        let unresolved = |value| referenced(value).is_some_and(|id| self.created.contains(&id));
        if set.values().any(unresolved) {
            return Err(unportable(Unportable::UnresolvedReference));
        }
        rename_references(&mut set, |id| self.records.entity(id));
        changes.extend(set.into_iter().map(|(field, value)| (field, Some(value))));
        Ok(())
    }

    fn held_of(aspect: &AspectKey, held: &Fields) -> Vec<FieldRef> {
        let of_aspect = held.keys().filter(|field| &field.aspect == aspect);
        of_aspect.cloned().collect()
    }
}
