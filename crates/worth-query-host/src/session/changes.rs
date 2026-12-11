//! Row-level change classification shared by commit diffs and live change
//! streams: which program rows were inserted, updated (and in which of
//! their aspects) or removed between two commits, of one branch or two.

use std::collections::BTreeMap;

use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::FieldId;
use worth_relational::{ReadView, RowDiff, PRESENCE};

use crate::home::Core;
use crate::{Error, PinnedSnapshot};

/// How one row changed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChangeKind {
    Inserted,
    /// Changed fields in declaration order. An endpoint-only change of
    /// an identified edge has no changed payload fields.
    Updated {
        fields: Vec<FieldId>,
    },
    Removed,
}

/// One program row that changed.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowChange {
    pub entity: EntityId,
    /// The declared entity the row belongs to.
    pub row: &'static str,
    pub kind: ChangeKind,
}

impl<P> PinnedSnapshot<P> {
    /// Disclosed changes since `earlier`, across branches of one home
    /// for the same principal and purpose.
    pub fn diff_from(&self, earlier: &Self) -> Result<Vec<RowChange>, Error> {
        let pinned = self.pinned();
        let mut rows = RowChanges::default();
        for diff in pinned.snapshot_diff(earlier.pinned())? {
            rows.note(&pinned.core, &diff);
        }
        Ok(rows.into_changes())
    }
}

/// The program rows `view` shows changed since the view `from` of the same
/// principal, in entity order. Bound the aspect buffer first, then
/// charge the grouped rows and their field lists to the byte window.
pub(crate) fn changes_between(
    core: &Core,
    view: &ReadView,
    from: &ReadView,
    bytes: usize,
) -> Result<Option<Vec<RowChange>>, Error> {
    let limit = bytes / size_of::<FieldId>();
    let mut rows = RowChanges::default();
    let within = view.diff_from_within(from, limit, &mut |diff| {
        rows.note(core, &diff);
        Ok(())
    })?;
    if !within {
        return Ok(None);
    }
    let changes = rows.into_changes();
    let mut used = std::mem::size_of_val(changes.as_slice());
    for change in &changes {
        if let ChangeKind::Updated { fields } = &change.kind {
            used = used.saturating_add(std::mem::size_of_val(fields.as_slice()));
        }
    }
    Ok((used <= bytes).then_some(changes))
}

/// The program rows a run of aspect-row diffs changed, as they accrue.
#[derive(Default)]
pub(super) struct RowChanges(BTreeMap<EntityId, RowChange>);

impl RowChanges {
    pub(crate) fn note(&mut self, core: &Core, diff: &RowDiff) {
        let shown = (diff.before.is_some(), diff.after.is_some());
        self.note_row(core, (diff.entity, diff.aspect), shown);
    }

    pub(super) fn note_row(
        &mut self,
        core: &Core,
        (entity, aspect): (EntityId, SchemaAspectId),
        shown: (bool, bool),
    ) {
        let Ok(layout) = core.lowered.layout(entity.table()) else {
            return;
        };
        let field = layout.field_id(aspect);
        if shown == (false, false)
            || (field.is_none() && aspect != PRESENCE && layout.endpoints != Some(aspect))
        {
            return;
        }
        let change = self.0.entry(entity).or_insert_with(|| RowChange {
            entity,
            row: layout.name,
            kind: ChangeKind::Updated { fields: Vec::new() },
        });
        match (aspect == PRESENCE, shown) {
            (true, (false, true)) => change.kind = ChangeKind::Inserted,
            (true, (true, false)) => change.kind = ChangeKind::Removed,
            _ => {
                if let ChangeKind::Updated { fields } = &mut change.kind {
                    fields.extend(field);
                }
            }
        }
    }

    pub(crate) fn into_changes(self) -> Vec<RowChange> {
        self.0
            .into_values()
            .map(|mut change| {
                if let ChangeKind::Updated { fields } = &mut change.kind {
                    fields.sort_unstable();
                    fields.dedup();
                    fields.shrink_to_fit();
                }
                change
            })
            .collect()
    }
}
