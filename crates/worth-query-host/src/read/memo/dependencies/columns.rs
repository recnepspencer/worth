//! Expand whole rows once, retaining every explicitly requested output.
use super::{Error, Lowered, WatchFootprint};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::PRESENCE;

type Aspects = BTreeSet<SchemaAspectId>;

#[derive(Default)]
pub(super) struct Columns {
    pub(super) rows: BTreeMap<EntityId, Aspects>,
    pub(super) tables: BTreeMap<TableId, Aspects>,
}

pub(super) fn include(
    lowered: &Lowered,
    table: TableId,
    selected: &Aspects,
    keys: &mut Aspects,
) -> Result<(), Error> {
    keys.insert(PRESENCE);
    if selected.is_empty() {
        let layout = lowered.layout(table)?;
        keys.extend(layout.slots.iter().map(|slot| slot.aspect));
        keys.extend(layout.evaluated.values());
        keys.extend(layout.endpoints);
    } else {
        keys.extend(selected);
    }
    Ok(())
}

impl Columns {
    pub(super) fn watch(&self) -> WatchFootprint {
        let mut watch = WatchFootprint::new();
        for (table, selected) in self
            .tables
            .iter()
            .map(|(&t, s)| (t, s))
            .chain(self.rows.iter().map(|(r, s)| (r.table(), s)))
        {
            for &aspect in selected {
                watch = watch.with(table, aspect);
            }
        }
        watch
    }
}
