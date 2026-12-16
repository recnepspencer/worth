//! The subject is the key. Release keeps the row and both counters.

use worth_id::EntityId;
use worth_value::{Timestamp, Value};

use super::super::{cell, StoredCell};
use crate::Error;

/// The last grant for a subject, including released and expired grants.
/// A grant is usable only while its holder and generation still match,
/// it is unreleased and the Home clock is strictly before its deadline.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LeaseState {
    pub subject: EntityId,
    pub holder: EntityId,
    pub generation: u64,
    /// Standalone homes issue grants in term zero.
    pub term: u64,
    pub expires_at: Timestamp,
    /// Advances on every acquisition, renewal and release.
    pub revision: u64,
    pub released: bool,
}

impl LeaseState {
    pub(crate) fn cell(self) -> StoredCell {
        let Self {
            subject: _,
            holder,
            generation,
            term,
            expires_at,
            revision,
            released,
        } = self;
        cell(vec![
            Value::Entity(holder),
            Value::UInt(generation),
            Value::UInt(term),
            Value::Timestamp(expires_at),
            Value::UInt(revision),
            Value::Bool(released),
        ])
    }

    pub fn decode(subject: EntityId, cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        let [Value::Entity(holder), Value::UInt(generation), Value::UInt(term), Value::Timestamp(expires_at), Value::UInt(revision), Value::Bool(released)] =
            *fields
        else {
            return Err(Error::Corrupt("lease row"));
        };
        if generation == 0 || revision < generation {
            return Err(Error::Corrupt("lease counters"));
        }
        Ok(Self {
            subject,
            holder,
            generation,
            term,
            expires_at,
            revision,
            released,
        })
    }
}
