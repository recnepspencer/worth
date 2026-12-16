//! The grant row: one home-wide, scope or branch grant, every field of it.

use worth_id::EntityId;
use worth_value::{Timestamp, Value};

use super::super::cell::{cell, StoredCell};
use crate::Error;

/// A stored grant: id, subject, built-in rights mask, allow or deny,
/// expiry, custom rights mask, start, parent grant, delegability, purpose,
/// ceiling and the branch it elevates on when it is an emergency elevation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct GrantRow {
    pub(crate) id: EntityId,
    pub(crate) subject: EntityId,
    pub builtin: u64,
    pub allow: bool,
    pub(crate) expires_at: Option<Timestamp>,
    pub custom: u64,
    pub(crate) valid_from: Option<Timestamp>,
    pub(crate) parent: Option<EntityId>,
    pub(crate) delegable: bool,
    pub(crate) purpose: Option<u32>,
    pub(crate) ceiling: Option<i64>,
    pub(crate) emergency: Option<u64>,
}

/// An optional field: `false` when absent, else what `present` reads.
fn absent_or<T>(
    value: &Value,
    present: impl FnOnce(&Value) -> Option<T>,
) -> Result<Option<T>, Error> {
    if *value == Value::Bool(false) {
        return Ok(None);
    }
    present(value).map(Some).ok_or(Error::Corrupt("grant row"))
}

fn instant(at: Option<Timestamp>) -> Value {
    at.map_or(Value::Bool(false), Value::Timestamp)
}

fn instant_of(value: &Value) -> Result<Option<Timestamp>, Error> {
    absent_or(value, |value| {
        let Value::Timestamp(at) = *value else {
            return None;
        };
        Some(at)
    })
}

impl GrantRow {
    pub(crate) fn cell(self) -> StoredCell {
        let Self {
            id,
            subject,
            builtin,
            allow,
            expires_at,
            custom,
            valid_from,
            parent,
            delegable,
            purpose,
            ceiling,
            emergency,
        } = self;
        cell(vec![
            Value::Entity(id),
            Value::Entity(subject),
            Value::UInt(builtin),
            Value::Bool(allow),
            instant(expires_at),
            Value::UInt(custom),
            instant(valid_from),
            parent.map_or(Value::Bool(false), Value::Entity),
            Value::Bool(delegable),
            purpose.map_or(Value::Bool(false), |purpose| {
                Value::UInt(u64::from(purpose))
            }),
            ceiling.map_or(Value::Bool(false), Value::Int),
            emergency.map_or(Value::Bool(false), Value::UInt),
        ])
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        let [Value::Entity(id), Value::Entity(subject), Value::UInt(builtin), Value::Bool(allow), expiry, Value::UInt(custom), start, parent, Value::Bool(delegable), purpose, ceiling, emergency] =
            fields
        else {
            return Err(Error::Corrupt("grant row"));
        };
        let parent = absent_or(parent, |value| {
            let Value::Entity(parent) = *value else {
                return None;
            };
            Some(parent)
        })?;
        let purpose = absent_or(purpose, |value| {
            let Value::UInt(raw) = *value else {
                return None;
            };
            u32::try_from(raw).ok()
        })?;
        let ceiling = absent_or(ceiling, |value| {
            let Value::Int(ceiling) = *value else {
                return None;
            };
            Some(ceiling)
        })?;
        let emergency = absent_or(emergency, |value| {
            let Value::UInt(branch) = *value else {
                return None;
            };
            Some(branch)
        })?;
        Ok(Self {
            id: *id,
            subject: *subject,
            builtin: *builtin,
            allow: *allow,
            expires_at: instant_of(expiry)?,
            custom: *custom,
            valid_from: instant_of(start)?,
            parent,
            delegable: *delegable,
            purpose,
            ceiling,
            emergency,
        })
    }
}
