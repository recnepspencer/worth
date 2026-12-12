//! A home's effect posture: whether its workers may send effects to the
//! outside world at all. A home starts live; an environment fork starts
//! inert, so nothing it enqueues — a forked schedule firing included —
//! reaches a real provider until the fork is explicitly opted in. The
//! posture is one durable home row, checked as each effect is claimed.

use std::collections::BTreeSet;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use crate::rows::{cell, Cell, RowKey, RowSpace, SystemCluster};
use crate::Error;

/// Which effects a home may dispatch.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum EffectPosture {
    /// Every effect may be dispatched.
    #[default]
    Live,
    /// No effect may be dispatched.
    Inert,
    /// Only effects bound for these destinations may be dispatched.
    Scoped(BTreeSet<u64>),
}

impl EffectPosture {
    /// Whether an effect bound for `destination` may be dispatched.
    pub fn admits(&self, destination: u64) -> bool {
        match self {
            Self::Live => true,
            Self::Inert => false,
            Self::Scoped(destinations) => destinations.contains(&destination),
        }
    }

    pub(crate) fn cell(&self) -> Cell {
        let (tag, destinations) = match self {
            Self::Live => (0, Vec::new()),
            Self::Inert => (1, Vec::new()),
            Self::Scoped(destinations) => (2, destinations.iter().copied().collect()),
        };
        let mut fields = vec![Value::UInt(tag)];
        fields.extend(destinations.into_iter().map(Value::UInt));
        cell(fields)
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        const CORRUPT: Error = Error::Corrupt("effect posture row");
        let mut numbers = fields.iter().map(|field| {
            if let Value::UInt(number) = field {
                Ok(*number)
            } else {
                Err(CORRUPT)
            }
        });
        let tag = numbers.next().ok_or(CORRUPT)??;
        let destinations = numbers.collect::<Result<BTreeSet<u64>, Error>>()?;
        match (tag, destinations.is_empty()) {
            (0, true) => Ok(Self::Live),
            (1, true) => Ok(Self::Inert),
            (2, _) if destinations.len() <= super::MAX_DESTINATIONS => {
                Ok(Self::Scoped(destinations))
            }
            _ => Err(CORRUPT),
        }
    }

    /// The posture `rows` record; a home with no row is live.
    pub(crate) fn of(rows: &RowSpace) -> Result<Self, Error> {
        rows.get(&posture_key())?
            .map_or(Ok(Self::Live), |row| Self::decode(row.cell()))
    }
}

/// The one row holding a home's effect posture.
pub(crate) fn posture_key() -> RowKey {
    RowKey::system(
        SystemCluster::EffectPosture,
        EntityId::new(TableId::new(0), 0, 0),
        SchemaAspectId::new(0),
    )
}
