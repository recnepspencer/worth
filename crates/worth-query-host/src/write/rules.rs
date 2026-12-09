//! Declared invariants, checked against the transaction's own rows before
//! it commits: each rule loads every scope its changed keys name exactly
//! once and refuses the batch on a violation.

use worth_id::EntityId;
use worth_query_decl::{KeyChange, ScopeSelect, StoredRow};
use worth_relational::Tx;

use super::WriteLog;
use crate::home::Core;
use crate::schema::EntityLayout;
use crate::Error;

pub(crate) fn check(core: &Core, tx: &mut Tx, log: &WriteLog) -> Result<(), Error> {
    for rule in core.program.rules() {
        let changes: Vec<KeyChange> = (log.changes.iter())
            .filter(|(entity, _)| *entity == rule.entity())
            .map(|(_, change)| *change)
            .collect();
        if changes.is_empty() {
            continue;
        }
        let layout = core.lowered.layout(rule.entity())?;
        let mut refused = None;
        let checked = rule.check_changes(&changes, |scope| {
            load(tx, layout, scope).map_err(|error| {
                refused = Some(error);
                worth_query_decl::Error::InvalidDeclaration {
                    item: rule.name().to_owned(),
                    reason: String::new(),
                }
            })
        });
        if let Some(error) = refused {
            return Err(error);
        }
        match checked {
            Ok(()) => {}
            Err(worth_query_decl::Error::RuleViolated { rule, message }) => {
                return Err(Error::Invariant {
                    rule,
                    message: message.into(),
                })
            }
            Err(other) => return Err(other.into()),
        }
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
