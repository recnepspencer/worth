//! The grant row: one home-wide, scope or branch grant, every field of it.

use worth_authz::Rights;
use worth_id::EntityId;
use worth_value::{Timestamp, Value};

use super::super::cell::{cell, StoredCell};
use crate::Error;

/// A stored grant: id, subject, rights, allow or deny, expiry, start,
/// parent grant, delegability, purpose, ceiling and the branch it elevates
/// on when it is an emergency elevation. The row holds the rights as the
/// built-in mask after the subject, the number of domain abilities after
/// the expiry and, after every other field, the digest of each domain
/// ability by ascending identity: never a position in a declaration, so
/// reordering or adding abilities moves no grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct GrantRow {
    pub(crate) id: EntityId,
    pub(crate) subject: EntityId,
    pub rights: Rights,
    pub allow: bool,
    pub(crate) expires_at: Option<Timestamp>,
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

/// How many domain abilities `rights` holds, as the row counts them.
fn domain_len(rights: &Rights) -> u64 {
    // At most `Rights::DOMAIN_CAPACITY`, which a u64 always holds.
    u64::try_from(rights.domain().len()).unwrap_or(u64::MAX)
}

impl GrantRow {
    pub(crate) fn cell(self) -> StoredCell {
        let Self {
            id,
            subject,
            rights,
            allow,
            expires_at,
            valid_from,
            parent,
            delegable,
            purpose,
            ceiling,
            emergency,
        } = self;
        let mut fields = vec![
            Value::Entity(id),
            Value::Entity(subject),
            Value::UInt(u64::from(rights.builtin_bits())),
            Value::Bool(allow),
            instant(expires_at),
            Value::UInt(domain_len(&rights)),
            instant(valid_from),
            parent.map_or(Value::Bool(false), Value::Entity),
            Value::Bool(delegable),
            purpose.map_or(Value::Bool(false), |purpose| {
                Value::UInt(u64::from(purpose))
            }),
            ceiling.map_or(Value::Bool(false), Value::Int),
            emergency.map_or(Value::Bool(false), Value::UInt),
        ];
        fields.extend(rights.domain().iter().map(|id| Value::UInt(id.get())));
        cell(fields)
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        let [Value::Entity(id), Value::Entity(subject), Value::UInt(builtin), Value::Bool(allow), expiry, Value::UInt(count), start, parent, Value::Bool(delegable), purpose, ceiling, emergency, domain @ ..] =
            fields
        else {
            return Err(Error::Corrupt("grant row"));
        };
        if u64::try_from(domain.len()).ok() != Some(*count)
            || !domain.iter().all(|value| matches!(value, Value::UInt(_)))
        {
            return Err(Error::Corrupt("grant row"));
        }
        let digests = domain.iter().filter_map(|value| {
            let Value::UInt(id) = *value else {
                return None;
            };
            Some(id)
        });
        let rights = Rights::from_stored(*builtin, digests)
            .ok_or(Error::Corrupt("unknown or unordered abilities"))?;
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
            rights,
            allow: *allow,
            expires_at: instant_of(expiry)?,
            valid_from: instant_of(start)?,
            parent,
            delegable: *delegable,
            purpose,
            ceiling,
            emergency,
        })
    }
}
