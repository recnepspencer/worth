//! The grant row: one home-wide, scope or branch grant, every field of it.

use worth_id::EntityId;
use worth_value::{Timestamp, Value};

use super::super::cell::{cell, Cell};
use crate::Error;

/// A stored grant: id, subject, built-in rights mask, allow or deny,
/// expiry, custom rights mask, start, parent grant, delegability, purpose,
/// ceiling and the branch it elevates on when it is an emergency elevation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct GrantRow {
    pub(crate) id: EntityId,
    pub(crate) subject: EntityId,
    pub(crate) builtin: u64,
    pub(crate) allow: bool,
    pub(crate) expires_at: Option<Timestamp>,
    pub(crate) custom: u64,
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
    match *value {
        Value::Timestamp(at) => Ok(Some(at)),
        Value::Bool(false) => Ok(None),
        Value::Bool(true)
        | Value::Int(_)
        | Value::UInt(_)
        | Value::Float(_)
        | Value::Decimal(_)
        | Value::BigInt(_)
        | Value::Text(_)
        | Value::Bytes(_)
        | Value::Date(_)
        | Value::Entity(_)
        | Value::Name(_)
        | Value::Blob(_)
        | Value::Secret(_)
        | Value::Stamp(_) => Err(Error::Corrupt("grant row")),
    }
}

impl GrantRow {
    pub(crate) fn cell(self) -> Cell {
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

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        let [Value::Entity(id), Value::Entity(subject), Value::UInt(builtin), Value::Bool(allow), expiry, Value::UInt(custom), start, parent, Value::Bool(delegable), purpose, ceiling, emergency] =
            fields
        else {
            return Err(Error::Corrupt("grant row"));
        };
        let parent = match *parent {
            Value::Entity(parent) => Some(parent),
            Value::Bool(false) => None,
            Value::Bool(true)
            | Value::Int(_)
            | Value::UInt(_)
            | Value::Float(_)
            | Value::Decimal(_)
            | Value::BigInt(_)
            | Value::Text(_)
            | Value::Bytes(_)
            | Value::Date(_)
            | Value::Timestamp(_)
            | Value::Name(_)
            | Value::Blob(_)
            | Value::Secret(_)
            | Value::Stamp(_) => return Err(Error::Corrupt("grant row")),
        };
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
