//! Row-level change classification shared by commit diffs and live change
//! streams: which program rows were inserted, updated (and in which of
//! their aspects) or removed between two commits, of one branch or two.

use std::collections::BTreeMap;

use worth_id::{EntityId, SchemaAspectId};
use worth_relational::{ReadView, RowDiff, PRESENCE};

use crate::home::Core;
use crate::schema::EntityLayout;
use crate::Error;

/// How one row changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChangeKind {
    Inserted,
    /// Bit `1 + i`: the `i`th declared field changed (bit 0, the row's
    /// presence, marks only an insert or removal).
    Updated {
        aspect_mask: u64,
    },
    Removed,
}

/// One program row that changed.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RowChange {
    pub entity: EntityId,
    /// The declared entity the row belongs to.
    pub row: &'static str,
    pub kind: ChangeKind,
}

/// The bit `aspect` takes in a change mask of `layout`, if it is one the
/// mask reports.
pub(crate) fn aspect_bit(layout: &EntityLayout, aspect: SchemaAspectId) -> Option<u32> {
    if aspect == PRESENCE {
        return Some(0);
    }
    (layout.field_of(aspect))
        .and_then(|field| u32::try_from(field + 1).ok())
        .filter(|bit| *bit < u64::BITS)
}

/// The program rows `view` shows changed since the view `from` of the same
/// principal, on `view`'s branch or another, in entity order; `None`,
/// before anything is buffered, when more than `limit` rows changed in
/// between.
pub(crate) fn changes_between(
    core: &Core,
    view: &ReadView,
    from: &ReadView,
    limit: usize,
) -> Result<Option<Vec<RowChange>>, Error> {
    let mut rows = RowChanges::default();
    let within = view.diff_from_within(from, limit, &mut |diff| {
        rows.note(core, &diff);
        Ok(())
    })?;
    Ok(within.then(|| rows.into_changes()))
}

/// The program rows a run of aspect-row diffs changed, as they accrue.
#[derive(Default)]
pub(crate) struct RowChanges(BTreeMap<EntityId, (&'static str, Option<ChangeKind>)>);

impl RowChanges {
    /// Counts `diff` toward its row, unless it is no program row's
    /// declared fields, counter or secret.
    pub(crate) fn note(&mut self, core: &Core, diff: &RowDiff) {
        let shown = (diff.before.is_some(), diff.after.is_some());
        self.note_row(core, (diff.entity, diff.aspect), shown);
    }

    /// Counts a change of `aspect` of `entity`, disclosed before and after
    /// as `shown` says, toward its row.
    pub(crate) fn note_row(
        &mut self,
        core: &Core,
        (entity, aspect): (EntityId, SchemaAspectId),
        shown: (bool, bool),
    ) {
        let Some(layout) = (core.lowered.layouts()).find(|layout| layout.table == entity.table())
        else {
            return;
        };
        let Some(bit) = aspect_bit(layout, aspect) else {
            return;
        };
        let kind = match (bit, shown.0, shown.1) {
            (0, false, true) => ChangeKind::Inserted,
            (0, true, false) => ChangeKind::Removed,
            (_, false, false) => return,
            _ => ChangeKind::Updated {
                aspect_mask: 1 << bit,
            },
        };
        let entry = self.0.entry(entity).or_insert((layout.name, None));
        entry.1 = Some(merge(entry.1, kind));
    }

    /// Every row changed, in entity order.
    pub(crate) fn into_changes(self) -> Vec<RowChange> {
        (self.0.into_iter())
            .filter_map(|(entity, (row, kind))| kind.map(|kind| RowChange { entity, row, kind }))
            .collect()
    }
}

fn merge(held: Option<ChangeKind>, next: ChangeKind) -> ChangeKind {
    match (held, next) {
        (Some(ChangeKind::Inserted), _) | (_, ChangeKind::Inserted) => ChangeKind::Inserted,
        (Some(ChangeKind::Removed), _) | (_, ChangeKind::Removed) => ChangeKind::Removed,
        (Some(ChangeKind::Updated { aspect_mask: a }), ChangeKind::Updated { aspect_mask: b }) => {
            ChangeKind::Updated { aspect_mask: a | b }
        }
        (None, next) => next,
    }
}
