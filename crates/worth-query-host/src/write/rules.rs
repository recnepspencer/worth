//! Declared invariants, checked against the transaction's own rows before
//! it commits: each rule loads every scope its changed keys name exactly
//! once and refuses the commit on a violation. A batch names its changed
//! keys as it writes them; a transaction the spine built (a merge, a pick,
//! a revert) has them derived from every entity it wrote, so a rule each
//! branch kept on its own is decided again over the combined rows (G7).

use worth_id::{EntityId, ScopeKey};
use worth_query_decl::{KeyChange, ScopeSelect, StoredRow};
use worth_relational::{MovedEntity, Tx};
use worth_value::Value;

use super::WriteLog;
use crate::home::Core;
use crate::schema::EntityLayout;
use crate::Error;

pub(crate) fn check(core: &Core, tx: &mut Tx, log: &WriteLog) -> Result<(), Error> {
    check_changes(core, tx, &log.changes)
}

/// Every declared invariant over the rows `tx` leaves, its changed keys
/// derived from the entities it wrote: each in the scope it stood in
/// before and the one it stands in now, under the parent it had and has,
/// so a row that left a partition or a parent re-decides both.
pub(crate) fn check_moved(core: &Core, tx: &mut Tx) -> Result<(), Error> {
    let mut changes = Vec::new();
    for moved in tx.moved_entities()? {
        let Some(layout) = (core.lowered.layouts()).find(|l| l.table == moved.entity.table())
        else {
            continue;
        };
        for change in moved_keys(tx, layout, moved)? {
            changes.push((layout.name, change));
        }
    }
    check_changes(core, tx, &changes)
}

/// The changed keys `moved` names under `layout`.
fn moved_keys(
    tx: &mut Tx,
    layout: &EntityLayout,
    moved: MovedEntity,
) -> Result<Vec<KeyChange>, Error> {
    let entity = moved.entity;
    let parent = |cell: Option<Vec<Value>>| match cell.as_deref() {
        Some([Value::Entity(parent)]) => Some(*parent),
        _ => None,
    };
    let (before, after) = match layout.owner {
        None => (None, None),
        Some(owner) => (
            parent(tx.base_get(entity, owner.aspect)?),
            match moved.after {
                Some(_) => parent(tx.get(entity, owner.aspect)?),
                None => None,
            },
        ),
    };
    let placed: [(Option<ScopeKey>, Option<EntityId>); 2] =
        [(moved.before, before), (moved.after, after)];
    let mut keys: Vec<KeyChange> = Vec::new();
    for (scope, parent) in placed {
        let Some(scope) = scope else { continue };
        let key = KeyChange::new(entity, scope);
        let key = parent.map_or(key, |parent| key.with_parent(parent));
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Ok(keys)
}

fn check_changes(
    core: &Core,
    tx: &mut Tx,
    changed: &[(&'static str, KeyChange)],
) -> Result<(), Error> {
    for rule in core.program.parts().rules {
        let changes: Vec<KeyChange> = (changed.iter())
            .filter(|(entity, _)| *entity == rule.entity())
            .map(|(_, change)| *change)
            .collect();
        if changes.is_empty() {
            continue;
        }
        let layout = core.lowered.layout(rule.table())?;
        rule.check_changes(&changes, |scope| load(tx, layout, scope))?;
    }
    Ok(())
}

fn load(tx: &mut Tx, layout: &EntityLayout, scope: ScopeSelect) -> Result<Vec<StoredRow>, Error> {
    let entities: Vec<EntityId> = match scope {
        ScopeSelect::Row(entity) => vec![entity],
        ScopeSelect::ChildrenOf(parent) => {
            let owner = layout.owner.ok_or(Error::unsupported(
                layout.name,
                "the rule reads children of an unowned entity",
            ))?;
            match tx.exists(parent)? {
                true => tx.targets(owner.relation, parent)?,
                false => Vec::new(),
            }
        }
        ScopeSelect::Partition(partition) => (tx.table_entities(layout.table)?.into_iter())
            .filter(|(_, scope)| *scope == partition)
            .map(|(entity, _)| entity)
            .collect(),
        ScopeSelect::Table => (tx.table_entities(layout.table)?.into_iter())
            .map(|(entity, _)| entity)
            .collect(),
    };
    let mut rows = Vec::with_capacity(entities.len());
    for entity in entities {
        let Some(scope) = tx.scope_of(entity)? else {
            continue;
        };
        if !tx.exists(entity)? {
            continue;
        }
        let row = tx.get(entity, layout.row)?.unwrap_or_default();
        let slots = layout.slots(&row, |aspect| {
            Ok(tx.get(entity, aspect)?.and_then(|mut total| total.pop()))
        })?;
        rows.push(StoredRow::new(entity, scope, slots));
    }
    Ok(rows)
}
