//! Row-level change classification shared by commit diffs and live change
//! streams: which program rows were inserted, updated (and in which of
//! their aspects) or removed between two commits.

use std::collections::BTreeMap;

use worth_id::{CommitId, EntityId, SchemaAspectId};
use worth_relational::ReadView;

use crate::home::Core;
use crate::schema::EntityLayout;
use crate::Error;

/// How one row changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChangeKind {
    Inserted,
    /// Bit 0: the declared fields; bit `1 + i`: the `i`th counter or secret
    /// field, in declaration order.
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
    if aspect == layout.row {
        return Some(0);
    }
    (layout.sides.iter().position(|(_, side)| *side == aspect))
        .and_then(|index| u32::try_from(index + 1).ok())
}

/// The program rows `view` shows changed since `from`, in entity order;
/// `None`, before anything is buffered, when more than `limit` rows were
/// written in between.
pub(crate) fn changes_between(
    core: &Core,
    view: &ReadView,
    from: CommitId,
    limit: usize,
) -> Result<Option<Vec<RowChange>>, Error> {
    let mut rows: BTreeMap<EntityId, (&'static str, Option<ChangeKind>)> = BTreeMap::new();
    let within = view.diff_from_within(from, limit, &mut |diff| {
        let Some(layout) = core
            .lowered
            .layouts()
            .find(|layout| layout.table == diff.entity.table())
        else {
            return Ok(());
        };
        let Some(bit) = aspect_bit(layout, diff.aspect) else {
            return Ok(());
        };
        let kind = match (bit, diff.before.is_some(), diff.after.is_some()) {
            (0, false, true) => ChangeKind::Inserted,
            (0, true, false) => ChangeKind::Removed,
            (_, false, false) => return Ok(()),
            _ => ChangeKind::Updated {
                aspect_mask: 1 << bit,
            },
        };
        let entry = rows.entry(diff.entity).or_insert((layout.name, None));
        entry.1 = Some(merge(entry.1, kind));
        Ok(())
    })?;
    Ok(within.then(|| {
        (rows.into_iter())
            .filter_map(|(entity, (row, kind))| kind.map(|kind| RowChange { entity, row, kind }))
            .collect()
    }))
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
