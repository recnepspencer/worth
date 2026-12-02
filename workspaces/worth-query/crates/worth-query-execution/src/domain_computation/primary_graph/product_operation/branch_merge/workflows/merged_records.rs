//! Read the actual authored result selected by the merge algebra.
use std::collections::BTreeMap;

use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::transactions::{
    planned_single_field_locator, AspectFieldPatch, FieldAuthoringPatch,
};

use super::super::conflict::{WorthQueryConflictSubject as Subject, WorthQueryMergeConflict};
use super::{Fate, FieldRef, MergeIntents, OpenedSides, WorkflowView};
use crate::domain_computation::primary_graph::workflow::merge::{
    WorkflowMergeDenial as Denial, WorkflowMergedRecords,
};

pub(super) struct MergedRecords<'d, 's, 'r, 'a> {
    sides: &'d OpenedSides<'s, 'r>,
    fates: &'d BTreeMap<EntityId, Fate>,
    target: &'d WorkflowView<'a>,
    births: BTreeMap<EntityId, &'d AspectFieldPatch>,
    updates: BTreeMap<EntityId, &'d FieldAuthoringPatch>,
    /// Fields the draft could not decide. Nothing is selected for them yet.
    conflicted: Vec<(EntityId, FieldRef)>,
}

impl<'d, 's, 'r, 'a> MergedRecords<'d, 's, 'r, 'a> {
    pub(super) fn new(
        sides: &'d OpenedSides<'s, 'r>,
        fates: &'d BTreeMap<EntityId, Fate>,
        target: &'d WorkflowView<'a>,
        (intents, conflicts): (&'d MergeIntents, &'d [WorthQueryMergeConflict]),
    ) -> Self {
        let conflicted = conflicts
            .iter()
            .filter_map(|conflict| match conflict.subject() {
                Subject::Field { entity, column } => {
                    Some((entity.identity()?, FieldRef::of(column.locator())?))
                }
                _ => None,
            })
            .collect();
        let updates = intents
            .entity_updates()
            .map(|update| (update.entity_id, &update.fields))
            .collect();
        Self {
            sides,
            fates,
            target,
            births: intents.entity_births().collect(),
            updates,
            conflicted,
        }
    }
}

impl WorkflowMergedRecords for MergedRecords<'_, '_, '_, '_> {
    fn holds(&self, record: EntityId) -> Result<bool, Denial> {
        self.sides
            .named_by_value(self.fates, record)
            .map_err(|_| Denial::RecordUnreadable)
    }

    fn one_identity(&self, record: EntityId) -> bool {
        let correspondence = &self.sides.correspondence;
        correspondence.in_target(record) == record
            && correspondence.in_source(record) == record
            && !correspondence.is_ambiguous(record)
    }

    fn field(
        &self,
        record: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<Option<Option<AspectValue>>, Denial> {
        let field = FieldRef::of(locator).ok_or(Denial::RecordUnreadable)?;
        if (self.conflicted.iter()).any(|(id, at)| *id == record && *at == field) {
            return Ok(None);
        }
        let planned = planned_single_field_locator(field.aspect, field.field);
        match self.fates.get(&record) {
            Some(Fate::Created) => Ok(self
                .births
                .get(&record)
                .map(|fields| fields.get(&planned).cloned())),
            Some(Fate::Deleted | Fate::Restored) => Ok(None),
            None => {
                if let Some(writes) = self.updates.get(&record) {
                    let aspect = locator.aspect().aspect_key();
                    if let Some(after) = writes.field_sets.get(&planned) {
                        return Ok(Some(Some(after.clone())));
                    }
                    if writes.aspect_clears.contains(aspect)
                        || writes.field_clears.contains(&planned)
                    {
                        return Ok(Some(None));
                    }
                }
                self.target.field(record, locator).map(Some)
            }
        }
    }
}
