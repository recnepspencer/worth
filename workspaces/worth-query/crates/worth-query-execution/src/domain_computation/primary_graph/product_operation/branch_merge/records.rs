//! Records as one exact commit holds them, as far as they may be shown.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    AspectValue, AuthoritativeRecordAspectState, ContractValidatedAspectValueView,
};
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::identity::{EntityId, KindId, PartitionId, RelationId};
use worth_relational::facade::runtime::{RelationalRuntime, VisibilityProjectionView};

use worth_runtime_world::facade::{CompositeCommitIdentity, CompositeRuntimeWorldCommit};

use super::disclosure::Projection;
use super::emergency_elevation::ElevationKinds;
use super::policies::FieldRef;
use super::WorthQueryBranchMergeDenial as Denial;

pub(super) type Fields = BTreeMap<FieldRef, AspectValue>;

/// A live entity and every field it holds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct EntityState {
    pub(super) id: EntityId,
    pub(super) kind: KindId,
    pub(super) fields: Fields,
}

/// A live relation, its endpoints and its payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct RelationState {
    pub(super) id: RelationId,
    pub(super) kind: KindId,
    pub(super) from: EntityId,
    pub(super) to: EntityId,
    pub(super) fields: Fields,
}

impl EntityState {
    /// Every record a reference field of this one names.
    pub(super) fn references(&self) -> impl Iterator<Item = (&FieldRef, EntityId)> {
        self.fields
            .iter()
            .filter_map(|(field, value)| Some((field, referenced(value)?)))
    }

    /// The same record with its references renamed.
    pub(super) fn renaming(mut self, rename: impl Fn(EntityId) -> EntityId) -> Self {
        rename_references(&mut self.fields, rename);
        self
    }
}

impl RelationState {
    /// The same relation with its endpoints and references renamed.
    pub(super) fn renaming(mut self, rename: impl Fn(EntityId) -> EntityId) -> Self {
        (self.from, self.to) = (rename(self.from), rename(self.to));
        rename_references(&mut self.fields, rename);
        self
    }
}

pub(super) fn rename_references(fields: &mut Fields, rename: impl Fn(EntityId) -> EntityId) {
    for value in fields.values_mut() {
        let Some(renamed) = referenced(value).map(&rename) else {
            continue;
        };
        if let AspectValue::EntityRef(held) = value {
            held.partition_id.0 = renamed.partition_id.0;
            held.local_slot.0 = renamed.local_slot_value();
            held.generation.0 = renamed.generation_value();
        }
    }
}

/// The reference that names a record.
pub(super) fn reference_to(id: EntityId) -> worth_foundational::facade::EntityId {
    worth_foundational::facade::EntityId::new(
        worth_foundational::facade::PartitionId(id.partition_id.0),
        id.local_slot_value(),
        id.generation_value(),
    )
}

/// The record a reference names.
pub(super) fn referenced(value: &AspectValue) -> Option<EntityId> {
    let AspectValue::EntityRef(held) = value else {
        return None;
    };
    Some(EntityId::new(
        PartitionId(held.partition_id.0),
        held.local_slot.0,
        held.generation.0,
    ))
}

/// The records of one commit, read as they are asked for.
pub(super) struct CommitRecords<'a> {
    view: VisibilityProjectionView,
    execution: &'a ExecutionRequest<'a, 'a>,
    shown: &'a Projection,
    elevation: &'a ElevationKinds,
}

impl<'a> CommitRecords<'a> {
    pub(super) fn open(
        runtime: &RelationalRuntime,
        execution: &'a ExecutionRequest<'a, 'a>,
        shown: &'a Projection,
        elevation: &'a ElevationKinds,
        basis: &AdmittedRelationalBranchBasis,
    ) -> Result<Self, Denial> {
        let view = runtime
            .read_truth()
            .project_observation(&basis.observation())
            .map_err(|_| Denial::HistoryUnavailable)?;
        Ok(Self {
            view,
            execution,
            shown,
            elevation,
        })
    }

    pub(super) fn entity(&self, id: EntityId) -> Result<Option<EntityState>, Denial> {
        self.view
            .read_exact_entity_state(self.execution, id, |metadata, state| {
                let kind = metadata.kind_id;
                let shown = metadata.entity_id == id
                    && self.shown.shows_entity(kind)
                    && self.shown.shows_record(kind, id)
                    && (self.shown.is_whole() || !self.elevation.entity(kind, state));
                shown.then(|| EntityState {
                    id,
                    kind,
                    fields: fields(state, |field| self.shown.shows_column(kind, field)),
                })
            })
            .map(Option::flatten)
            .map_err(|_| Denial::RecordUnreadable)
    }

    pub(super) fn relation(&self, id: RelationId) -> Result<Option<RelationState>, Denial> {
        self.view
            .read_exact_relation_state(self.execution, id, |metadata, state| {
                let kind = metadata.kind_id;
                let shown = metadata.relation_id == id && self.shown.shows_relation(kind);
                if !shown
                    || !self.shows_end(metadata.source)?
                    || !self.shows_end(metadata.target)?
                    || (!self.shown.is_whole()
                        && self.elevation_relation(kind, metadata.source, metadata.target)?)
                {
                    return Ok(None);
                }
                Ok(Some(RelationState {
                    id,
                    kind,
                    from: metadata.source,
                    to: metadata.target,
                    // Relation disclosure grants adjacency. Payload columns
                    // require whole-product disclosure.
                    fields: if self.shown.is_whole() {
                        fields(state, |_| true)
                    } else {
                        Fields::new()
                    },
                }))
            })
            .map_err(|_| Denial::RecordUnreadable)?
            .transpose()
            .map(Option::flatten)
    }

    /// Whether a record a relation joins is shown. Where a reach allows records,
    /// one this commit does not hold as such is not.
    fn shows_end(&self, end: EntityId) -> Result<bool, Denial> {
        if !self.shown.filters_records() {
            return Ok(true);
        }
        self.view
            .read_exact_entity_state(self.execution, end, |metadata, _| {
                metadata.entity_id == end && self.shown.shows_record(metadata.kind_id, end)
            })
            .map(|shown| shown == Some(true))
            .map_err(|_| Denial::RecordUnreadable)
    }

    pub(super) fn is_elevation_entity(&self, id: EntityId) -> Result<bool, Denial> {
        self.view
            .read_exact_entity_state(self.execution, id, |metadata, state| {
                self.elevation.entity(metadata.kind_id, state)
            })
            .map(|matched| matched.unwrap_or(false))
            .map_err(|_| Denial::RecordUnreadable)
    }

    pub(super) fn is_elevation_relation(&self, id: RelationId) -> Result<bool, Denial> {
        let metadata = self
            .view
            .read_exact_relation_metadata(self.execution, id)
            .map_err(|_| Denial::RecordUnreadable)?;
        match metadata {
            Some(held) => self.elevation_relation(held.kind_id, held.source, held.target),
            None => Ok(false),
        }
    }

    fn elevation_relation(
        &self,
        kind: KindId,
        from: EntityId,
        to: EntityId,
    ) -> Result<bool, Denial> {
        match self.elevation.relation_by_kind(kind) {
            Some(answer) => Ok(answer),
            None => Ok(self.is_elevation_entity(from)? || self.is_elevation_entity(to)?),
        }
    }
}

/// Records at the commits of a range, each opened once.
pub(super) struct HistoricalRecords<'a> {
    runtime: &'a RelationalRuntime,
    execution: &'a ExecutionRequest<'a, 'a>,
    shown: &'a Projection,
    elevation: &'a ElevationKinds,
    opened: RefCell<BTreeMap<CompositeCommitIdentity, Rc<CommitRecords<'a>>>>,
}

impl<'a> HistoricalRecords<'a> {
    pub(super) fn new(
        runtime: &'a RelationalRuntime,
        execution: &'a ExecutionRequest<'a, 'a>,
        shown: &'a Projection,
        elevation: &'a ElevationKinds,
    ) -> Self {
        Self {
            runtime,
            execution,
            shown,
            elevation,
            opened: RefCell::default(),
        }
    }

    pub(super) fn at(
        &self,
        commit: &CompositeRuntimeWorldCommit,
    ) -> Result<Rc<CommitRecords<'a>>, Denial> {
        if let Some(opened) = self.opened.borrow().get(commit.identity()) {
            return Ok(Rc::clone(opened));
        }
        let basis = commit.basis().relational_basis();
        let records = CommitRecords::open(
            self.runtime,
            self.execution,
            self.shown,
            self.elevation,
            basis,
        )?;
        let records = Rc::new(records);
        self.opened
            .borrow_mut()
            .insert(*commit.identity(), Rc::clone(&records));
        Ok(records)
    }

    pub(super) fn entity(
        &self,
        commit: &CompositeRuntimeWorldCommit,
        id: EntityId,
    ) -> Result<Option<EntityState>, Denial> {
        self.at(commit)?.entity(id)
    }

    pub(super) fn relation(
        &self,
        commit: &CompositeRuntimeWorldCommit,
        id: RelationId,
    ) -> Result<Option<RelationState>, Denial> {
        self.at(commit)?.relation(id)
    }
}

/// A scalar aspect holds no named field, and no application column is one.
pub(super) fn fields(
    state: Option<&AuthoritativeRecordAspectState>,
    shown: impl Fn(&FieldRef) -> bool,
) -> Fields {
    let mut fields = Fields::new();
    for (aspect, value) in state
        .into_iter()
        .flat_map(|state| state.aspects().entries())
    {
        if let ContractValidatedAspectValueView::Struct(held) = value.view() {
            fields.extend(held.fields().filter_map(|(field, value)| {
                let field = FieldRef {
                    aspect: aspect.clone(),
                    field: field.clone(),
                };
                shown(&field).then(|| (field, value.clone()))
            }));
        }
    }
    fields
}
