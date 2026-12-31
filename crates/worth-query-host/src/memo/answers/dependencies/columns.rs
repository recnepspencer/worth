//! Expand whole rows once, retaining every explicitly requested output.
use super::Lowered;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{FieldSelection, PRESENCE};

type Aspects = BTreeSet<SchemaAspectId>;

#[derive(Default)]
pub(super) struct Columns {
    pub(super) rows: BTreeMap<EntityId, Aspects>,
    pub(super) tables: BTreeMap<TableId, Aspects>,
}

pub(super) fn include(
    lowered: &Lowered,
    table: TableId,
    selected: &FieldSelection,
    keys: &mut Aspects,
) -> bool {
    keys.insert(PRESENCE);
    // Home-only identities have no branch projection.
    let Ok(layout) = lowered.layout(table) else {
        return false;
    };
    match selected {
        FieldSelection::Whole => keys.extend(layout.field_slots().map(|slot| slot.aspect())),
        FieldSelection::Fields(fields) => keys.extend(fields),
    }
    true
}
