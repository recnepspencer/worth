//! Where a name is disclosed: the scope every entity disclosing it shares.

use std::collections::BTreeSet;

use worth_id::EntityId;
use worth_schema::CoDisclosure;
use worth_value::Value;

use super::super::record::Record;
use super::super::NameHolder;
use crate::rows::{cell, out_range, Draft, RowKey, StoredCell, NO_ITEM};
use crate::Error;

/// The disclosure scope of `entity` as a producer's discloser reads it:
/// the owner its one owner edge points at for a row of a child table, and
/// the entity itself otherwise, so two entities share a scope exactly when
/// one is the other or both are disclosed with one owner.
fn scope_of(classes: &CoDisclosure, rows: &mut Draft, entity: EntityId) -> Result<EntityId, Error> {
    let Some(child) = classes.child(entity.table()) else {
        return Ok(entity);
    };
    let mut owner = None;
    rows.scan(&out_range(entity, child.via), |key, _| {
        if key.item() != NO_ITEM {
            owner = owner.or(Some(key.item()));
        }
    })?;
    Ok(owner.unwrap_or(entity))
}

/// Where a name is disclosed: the one scope every entity disclosing it
/// shares, if they share one, and those of them that rows of a child table
/// are, whose owner edge can move it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Placed {
    pub(super) scope: Option<EntityId>,
    pub(super) children: Vec<EntityId>,
    pub(super) side: Option<RowKey>,
}

impl Placed {
    pub(super) fn of(
        classes: &CoDisclosure,
        rows: &mut Draft,
        record: &Record,
    ) -> Result<Self, Error> {
        if record.state.holder() == NameHolder::Group {
            return Ok(Self::default());
        }
        let mut scopes = BTreeSet::new();
        let mut children = BTreeSet::new();
        for entity in record.disclosers() {
            if classes.child(entity.table()).is_some() {
                children.insert(entity);
            }
            scopes.insert(scope_of(classes, rows, entity)?);
        }
        let scope = match <[EntityId; 1]>::try_from(Vec::from_iter(scopes)) {
            Ok([scope]) => Some(scope),
            Err(_) => None,
        };
        let side = match (record.split_origin(), &record.discriminator, record.owner) {
            (Some(origin), crate::naming::Discriminator::Typed(side), Some(owner))
                if !record.state.is_live() && record.successors.is_empty() =>
            {
                Some(super::side_key(owner, origin, side))
            }
            _ => None,
        };
        Ok(Self {
            scope,
            side,
            children: children.into_iter().collect(),
        })
    }

    pub(super) fn cell(&self) -> StoredCell {
        let scope = Value::Entity(self.scope.unwrap_or(NO_ITEM));
        cell(
            [scope]
                .into_iter()
                .chain(self.side.into_iter().flat_map(|key| {
                    [
                        Value::Bool(true),
                        Value::Entity(key.entity()),
                        Value::Entity(key.item()),
                    ]
                }))
                .chain(self.children.iter().copied().map(Value::Entity))
                .collect(),
        )
    }

    pub(super) fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let corrupt = Error::Corrupt("name scope row");
        let Some((Value::Entity(scope), children)) = cell.fields()?.split_first() else {
            return Err(corrupt);
        };
        let (side, children) = match children {
            [Value::Bool(true), Value::Entity(high), Value::Entity(low), rest @ ..] => (
                Some(
                    RowKey::system(
                        crate::rows::SystemCluster::NameScopes,
                        *high,
                        worth_id::SchemaAspectId::new(super::SUPPRESSED),
                    )
                    .with_item(*low),
                ),
                rest,
            ),
            _ => (None, children),
        };
        let children = (children.iter())
            .map(|value| {
                let Value::Entity(entity) = value else {
                    return Err(Error::Corrupt("name scope row"));
                };
                Ok(*entity)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            scope: (*scope != NO_ITEM).then_some(*scope),
            side,
            children,
        })
    }
}
