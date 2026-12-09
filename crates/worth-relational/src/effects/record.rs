//! One row of the home effect ledger: what to send, where, under which
//! idempotency key, and how far sending it has got.

use sha2::{Digest, Sha256};
use worth_id::{BranchId, EntityId, HomeIncarnation, SchemaAspectId, TableId};
use worth_value::{BlobRef, InlineBytes, Value};

use crate::rows::{cell, Cell, RowKey, Scope, SystemCluster};
use crate::Error;

/// Where an effect's state machine stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EffectState {
    /// Committed with its intent; nothing has left the home.
    Pending,
    /// Claimed by a worker of `incarnation` under claim generation
    /// `claim`, which may send it until `lease_until`.
    InFlight {
        incarnation: HomeIncarnation,
        claim: u64,
        lease_until: u64,
    },
    /// The provider accepted it and will finish it.
    Accepted,
    Completed,
    /// It may or may not have happened; reconcile with the provider.
    Uncertain,
    Failed,
    /// Cancelled by an undo before anything was sent.
    Cancelled,
}

impl EffectState {
    /// Whether anything may have left the home.
    pub fn was_sent(self) -> bool {
        !matches!(self, Self::Pending | Self::Cancelled)
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    fn fields(self) -> [u64; 4] {
        match self {
            Self::Pending => [0, 0, 0, 0],
            Self::InFlight {
                incarnation,
                claim,
                lease_until,
            } => [1, incarnation.get(), claim, lease_until],
            Self::Accepted => [2, 0, 0, 0],
            Self::Completed => [3, 0, 0, 0],
            Self::Uncertain => [4, 0, 0, 0],
            Self::Failed => [5, 0, 0, 0],
            Self::Cancelled => [6, 0, 0, 0],
        }
    }

    fn from_fields(fields: [u64; 4]) -> Result<Self, Error> {
        Ok(match fields {
            [0, ..] => Self::Pending,
            [1, incarnation, claim, lease_until] => Self::InFlight {
                incarnation: HomeIncarnation::new(incarnation),
                claim,
                lease_until,
            },
            [2, ..] => Self::Accepted,
            [3, ..] => Self::Completed,
            [4, ..] => Self::Uncertain,
            [5, ..] => Self::Failed,
            [6, ..] => Self::Cancelled,
            _ => return Err(Error::Corrupt("effect state")),
        })
    }
}

/// The provider idempotency key: equal for every attempt of one effect,
/// whichever worker or incarnation sends it.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct IdempotencyKey {
    pub destination: u64,
    pub operation: u64,
    pub payload_digest: [u8; 32],
}

/// An effect's payload: inline bytes or a committed blob.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EffectPayload {
    Inline(InlineBytes),
    Blob(BlobRef),
}

/// What an action asks the home to send.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectIntent {
    pub destination: u64,
    pub operation: u64,
    pub payload: EffectPayload,
}

impl EffectIntent {
    pub fn key(&self) -> IdempotencyKey {
        let mut hash = Sha256::new();
        match &self.payload {
            EffectPayload::Inline(bytes) => {
                hash.update(b"inline\0");
                hash.update(bytes.as_bytes());
            }
            EffectPayload::Blob(blob) => {
                hash.update(b"blob\0");
                hash.update(blob.to_bytes());
            }
        }
        IdempotencyKey {
            destination: self.destination,
            operation: self.operation,
            payload_digest: hash.finalize().into(),
        }
    }
}

/// One ledger row, decoded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectRecord {
    pub(crate) id: u64,
    pub(crate) intent: EffectIntent,
    pub(crate) origin: BranchId,
    /// The branch clock of the commit that enqueued it.
    pub(crate) origin_clock: u64,
    /// The incarnation of the origin branch when the effect was enqueued.
    pub(crate) origin_incarnation: HomeIncarnation,
    pub(crate) state: EffectState,
    pub(crate) claims: u64,
    pub(crate) dispatchable: bool,
}

impl EffectRecord {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn intent(&self) -> &EffectIntent {
        &self.intent
    }

    pub fn state(&self) -> EffectState {
        self.state
    }

    pub fn origin(&self) -> BranchId {
        self.origin
    }

    /// Whether a worker of this home may claim it (false for effects an
    /// environment fork inherited).
    pub fn is_dispatchable(&self) -> bool {
        self.dispatchable
    }

    pub(crate) fn cell(&self) -> Cell {
        let payload = match &self.intent.payload {
            EffectPayload::Inline(bytes) => Value::Bytes(bytes.clone()),
            EffectPayload::Blob(blob) => Value::Blob(*blob),
        };
        let mut fields = vec![
            Value::UInt(self.id),
            Value::UInt(self.intent.destination),
            Value::UInt(self.intent.operation),
            payload,
            Value::UInt(self.origin.get()),
            Value::UInt(self.origin_clock),
            Value::UInt(self.claims),
            Value::Bool(self.dispatchable),
        ];
        fields.extend(self.state.fields().map(Value::UInt));
        fields.push(Value::UInt(self.origin_incarnation.get()));
        cell(fields)
    }

    pub(crate) fn decode(cell: &Cell) -> Result<Self, Error> {
        let corrupt = Error::Corrupt("effect ledger row");
        let uint = |at: usize| match cell.get(at) {
            Some(Value::UInt(value)) => Ok(*value),
            _ => Err(corrupt.clone()),
        };
        let payload = match cell.get(3) {
            Some(Value::Bytes(bytes)) => EffectPayload::Inline(bytes.clone()),
            Some(Value::Blob(blob)) => EffectPayload::Blob(*blob),
            _ => return Err(corrupt.clone()),
        };
        let dispatchable = match cell.get(7) {
            Some(Value::Bool(flag)) => *flag,
            _ => return Err(corrupt.clone()),
        };
        Ok(Self {
            id: uint(0)?,
            intent: EffectIntent {
                destination: uint(1)?,
                operation: uint(2)?,
                payload,
            },
            origin: BranchId::new(uint(4)?),
            origin_clock: uint(5)?,
            origin_incarnation: HomeIncarnation::new(uint(12)?),
            claims: uint(6)?,
            dispatchable,
            state: EffectState::from_fields([uint(8)?, uint(9)?, uint(10)?, uint(11)?])?,
        })
    }
}

pub(crate) fn effect_key(id: u64) -> RowKey {
    RowKey::system(
        Scope::Home,
        SystemCluster::Effects,
        EntityId::new(TableId::new(0), id, 0),
        SchemaAspectId::new(0),
    )
}
