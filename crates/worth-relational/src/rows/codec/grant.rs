//! The grant row: one home-wide, scope or branch grant, every field of it.

use worth_id::EntityId;
use worth_value::{Timestamp, Value};

use super::super::cell::{cell, Cell};
use crate::Error;

/// A stored grant: id, subject, built-in rights mask, allow or deny,
/// expiry, custom rights mask, start, parent grant and delegability.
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
        ])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        let [Value::Entity(id), Value::Entity(subject), Value::UInt(builtin), Value::Bool(allow), expiry, Value::UInt(custom), start, parent, Value::Bool(delegable)] =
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
        })
    }
}
