//! What a live page's frame tells: the rows that left, entered or changed
//! since the last frame. A change carries only the fields whose disclosed
//! value differs from the one last delivered, found by comparing the two
//! disclosures field by field, never from how the rows were stored: a
//! field the principal may not read is withheld alike before and after,
//! so a change to it is never told.

use std::collections::BTreeMap;
use std::marker::PhantomData;

use worth_authz::DisclosedField;
use worth_id::EntityId;
use worth_query_decl::{Disclosed, FieldRef, FieldType, WorthRow};

use super::{Frame, PageFrame};
use crate::disclose::{observed, DisclosedEntity, Slots};
use crate::query::QueryPage;
use crate::Error;

/// How one row of a live page changed since the last frame.
#[derive(Clone, Debug)]
pub enum RowDelta<E> {
    /// The row entered the page at position `at` of the page now.
    Enter { at: usize, row: DisclosedEntity<E> },
    /// A row on the page whose disclosed fields `fields` changed.
    Update {
        entity: EntityId,
        fields: FieldPatch<E>,
    },
    /// The row left the page.
    Leave(EntityId),
}

impl<E> RowDelta<E> {
    /// Applies the delta to the rows the frames before it built: a frame's
    /// deltas applied in turn to the rows of the last `Reset` rebuild the
    /// page it describes.
    pub fn apply(self, rows: &mut Vec<DisclosedEntity<E>>) {
        match self {
            Self::Leave(entity) => rows.retain(|row| row.entity() != entity),
            Self::Enter { at, row } => rows.insert(at.min(rows.len()), row),
            Self::Update { entity, fields } => {
                if let Some(held) = rows.iter_mut().find(|held| held.entity() == entity) {
                    fields.apply(held.slots_mut());
                }
            }
        }
    }
}

/// The fields of one row of `E` whose disclosure changed, each as it is
/// disclosed now; `None` where the field now holds nothing.
pub struct FieldPatch<E> {
    fields: Vec<(usize, Option<DisclosedField>)>,
    row: PhantomData<fn() -> E>,
}

impl<E> Clone for FieldPatch<E> {
    fn clone(&self) -> Self {
        Self {
            fields: self.fields.clone(),
            row: PhantomData,
        }
    }
}

impl<E> std::fmt::Debug for FieldPatch<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<E> FieldPatch<E> {
    /// The fields whose disclosure differs between `before` and `after`.
    fn between(before: &Slots, after: &Slots) -> Self {
        let width = before.len().max(after.len());
        let fields = (0..width)
            .filter_map(|field| {
                let now = after.get(field).cloned().flatten();
                (before.get(field).cloned().flatten() != now).then_some((field, now))
            })
            .collect();
        Self {
            fields,
            row: PhantomData,
        }
    }

    /// How many fields changed.
    pub fn len(&self) -> usize {
        self.fields.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Each changed field's index, and its disclosure now.
    pub fn iter(&self) -> impl Iterator<Item = (usize, Option<&DisclosedField>)> + '_ {
        (self.fields.iter()).map(|(field, now)| (*field, now.as_ref()))
    }

    fn apply(self, slots: &mut Slots) {
        for (field, now) in self.fields {
            if let Some(slot) = slots.get_mut(field) {
                *slot = now;
            }
        }
    }
}

impl<E: WorthRow> FieldPatch<E> {
    /// The field as the reader observes it now, when it changed; `None`
    /// when it did not. Read as [`DisclosedEntity::value`] reads it.
    pub fn get<T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<Disclosed<T>>, Error> {
        let changed = self.fields.iter().find(|(at, _)| *at == field.index());
        changed.map(|(_, now)| observed(now.as_ref())).transpose()
    }
}

/// The frame that brings a consumer holding `last` to `page`, whose rows
/// are `now`: `Reset` when rows both hold changed order; otherwise every
/// row that left, then every row that entered or changed, in the page's
/// order, so applying them in turn rebuilds the page. A fold that moved
/// with no row changing delivers an empty `Delta`.
pub(super) fn frame<E>(
    last: &[(EntityId, Slots)],
    now: &[(EntityId, Slots)],
    page: QueryPage<E>,
) -> PageFrame<E> {
    let before: BTreeMap<EntityId, &Slots> = (last.iter()).map(|(e, s)| (*e, s)).collect();
    let after: BTreeMap<EntityId, &Slots> = (now.iter()).map(|(e, s)| (*e, s)).collect();
    let kept = |rows: &[(EntityId, Slots)], other: &BTreeMap<EntityId, &Slots>| {
        (rows.iter())
            .filter(|(entity, _)| other.contains_key(entity))
            .map(|(entity, _)| *entity)
            .collect::<Vec<_>>()
    };
    if kept(last, &after) != kept(now, &before) {
        return Frame::Reset(page);
    }
    let mut deltas: Vec<RowDelta<E>> = (last.iter())
        .filter(|(entity, _)| !after.contains_key(entity))
        .map(|(entity, _)| RowDelta::Leave(*entity))
        .collect();
    for (at, (row, (entity, slots))) in page.into_rows().into_iter().zip(now).enumerate() {
        match before.get(entity) {
            None => deltas.push(RowDelta::Enter { at, row }),
            Some(seen) => {
                let fields = FieldPatch::between(seen, slots);
                if !fields.is_empty() {
                    deltas.push(RowDelta::Update {
                        entity: *entity,
                        fields,
                    });
                }
            }
        }
    }
    Frame::Delta(deltas)
}
