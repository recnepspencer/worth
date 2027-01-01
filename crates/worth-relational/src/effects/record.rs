//! One row of the home effect ledger: what to send, where, under which
//! idempotency key, and how far sending it has got.

use worth_id::{
    BranchId, Derivation, Domain, EntityId, HomeId, HomeIncarnation, SchemaAspectId, TableId,
};
use worth_value::{BlobRef, RawBytes};

use crate::rows::{EffectRow, PayloadCell, RowKey, StoredCell, SystemCluster};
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
    pub(super) fn cancelled(self) -> bool {
        self == Self::Cancelled
    }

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
/// whichever worker or incarnation sends it, and distinct across homes —
/// an environment fork and its parent sending the same intent to one
/// provider account never share a key.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct EffectKey {
    pub home: HomeId,
    pub destination: u64,
    pub operation: u64,
    pub payload_digest: [u8; 32],
}

impl crate::EffectInput {
    /// One canonical commitment to the ordered sources and their versions.
    pub fn digest(inputs: &[Self]) -> [u8; 32] {
        let mut hash = Derivation::new(Domain::Effect).fixed(b"worth.effect.inputs\0");
        for input in inputs {
            hash = hash
                .fixed(&input.entity.to_le_bytes())
                .u64(u64::from(input.aspect.get()))
                .fixed(&input.blob.to_bytes());
        }
        hash.finish()
    }
}

/// An effect's payload: inline bytes or a committed blob.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EffectPayload {
    Inline(RawBytes),
    Blob(BlobRef),
    /// A typed inline message with ordered, governed source fields.
    WithInputs(RawBytes, Vec<crate::EffectInput>),
}

impl EffectPayload {
    pub fn inputs(&self) -> &[crate::EffectInput] {
        match self {
            Self::WithInputs(_, inputs) => inputs,
            Self::Inline(_) | Self::Blob(_) => &[],
        }
    }

    fn cell(&self) -> PayloadCell {
        match self {
            Self::Inline(bytes) | Self::WithInputs(bytes, _) => PayloadCell::Inline(bytes.clone()),
            Self::Blob(blob) => PayloadCell::Blob(*blob),
        }
    }

    fn of_cell(cell: PayloadCell, inputs: Vec<crate::EffectInput>) -> Self {
        match cell {
            PayloadCell::Inline(bytes) if !inputs.is_empty() => Self::WithInputs(bytes, inputs),
            PayloadCell::Inline(bytes) => Self::Inline(bytes),
            PayloadCell::Blob(blob) => Self::Blob(blob),
        }
    }

    /// The payload as its ledger row stores it, so what seals, stages or
    /// traces an effect stores and keeps the blob its row will name.
    pub(crate) fn stored(&self) -> StoredCell {
        self.cell().stored(self.inputs())
    }

    /// All references needed to replay the enqueue, including inline spill.
    pub fn held_blobs(&self) -> Vec<BlobRef> {
        self.stored().held_blobs().copied().collect()
    }
}

/// The destination reserved for audit records. An audit is delivered by
/// landing: the ledger records it completed and never dispatches it, so no
/// undo cancels it and no revert takes it back.
pub const AUDIT_DESTINATION: u64 = u64::MAX;

/// What an action asks the home to send.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectIntent {
    pub destination: u64,
    pub operation: u64,
    pub payload: EffectPayload,
    /// Per-effect send limit; `None` uses the home's [`EffectRetry`](super::EffectRetry) default.
    pub max_sends: Option<u32>,
}

impl EffectIntent {
    /// Whether `self` and `other` name the same provider operation,
    /// ignoring per-effect scheduling metadata such as `max_sends`.
    pub fn same_operation(&self, other: &Self) -> bool {
        self.destination == other.destination
            && self.operation == other.operation
            && self.payload == other.payload
    }

    /// The key this intent is sent under from `home`.
    pub fn key(&self, home: HomeId) -> EffectKey {
        let hash = Derivation::new(Domain::Effect);
        let hash = match &self.payload {
            EffectPayload::Inline(bytes) => hash.fixed(b"inline\0").fixed(bytes.as_bytes()),
            EffectPayload::WithInputs(bytes, inputs) => hash
                .fixed(b"inputs\0")
                .fixed(&crate::EffectInput::digest(inputs))
                .fixed(bytes.as_bytes()),
            EffectPayload::Blob(blob) => hash.fixed(b"blob\0").fixed(&blob.to_bytes()),
        };
        EffectKey {
            home,
            destination: self.destination,
            operation: self.operation,
            payload_digest: hash.finish(),
        }
    }
}

use crate::EffectDisposition;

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
    pub(crate) progress: crate::rows::EffectProgress,
    pub(crate) dispatchable: bool,
    pub(crate) released: bool,
}

/// The ledger cells selected by a bound receipt, on the receipt's own root.
/// Callers cannot substitute another list of ids or supply their own cells.
#[derive(Debug)]
pub struct ReplayEffects {
    pub(crate) branch: BranchId,
    pub(crate) rows: Vec<(u64, StoredCell)>,
}

impl ReplayEffects {
    /// Original effect IDs in sending order, independent of current ledger state.
    pub fn ids(&self) -> Vec<u64> {
        self.rows.iter().map(|(id, _)| *id).collect()
    }
}

impl EffectRecord {
    pub(super) fn bump(&mut self) -> Result<(), Error> {
        self.progress.revision = self
            .progress
            .revision
            .checked_add(1)
            .ok_or(Error::EffectState { effect: self.id })?;
        Ok(())
    }

    pub fn replayed(effects: ReplayEffects) -> Result<Vec<Self>, Error> {
        effects
            .rows
            .into_iter()
            .map(|(id, cell)| {
                let record = decode_effect(&cell)?;
                if record.id != id || record.origin != effects.branch {
                    return Err(Error::Corrupt("foreign receipt effect"));
                }
                Ok(record)
            })
            .collect()
    }

    /// Only live custody can open an object, including after probe resumption.
    pub fn retained_input(&self, index: usize) -> Option<crate::EffectInput> {
        if self.released {
            return None;
        }
        self.intent.payload.inputs().get(index).copied()
    }

    pub fn generation(&self) -> u64 {
        self.claims
    }
    pub fn sends(&self) -> u32 {
        self.progress.sends
    }
    pub fn probes(&self) -> u32 {
        self.progress.probes
    }
    pub fn revision(&self) -> u64 {
        self.progress.revision
    }
    pub fn policy_revision(&self) -> u64 {
        self.progress.policy
    }
    pub fn disposition(&self) -> EffectDisposition {
        self.progress.disposition
    }
    pub fn next_due(&self) -> Option<worth_value::Timestamp> {
        (self.is_dispatchable() && !self.state.is_terminal() && !self.progress.disposition.parked())
            .then(|| {
                i64::try_from(self.progress.due)
                    .ok()
                    .map(worth_value::Timestamp::from_unix_micros)
            })
            .flatten()
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn intent(&self) -> &EffectIntent {
        &self.intent
    }

    pub fn state(&self) -> EffectState {
        self.state
    }

    pub fn origin_incarnation(&self) -> HomeIncarnation {
        self.origin_incarnation
    }
    pub fn origin(&self) -> BranchId {
        self.origin
    }

    /// Whether this ledger owns the effect, including queued duplicates.
    pub fn dispatch_enabled(&self) -> bool {
        self.dispatchable
    }

    pub fn waiting_on(&self) -> Option<u64> {
        self.progress.waiting_on
    }

    pub fn due_micros(&self) -> u64 {
        self.progress.due
    }

    pub fn claim_start_micros(&self) -> u64 {
        self.progress.start
    }

    pub fn reserved_until_micros(&self) -> u64 {
        self.progress.reserved
    }

    /// Whether the ledger permits driving this row. Inherited effects and
    /// duplicate operations owned by another ledger row stay inactive.
    pub fn is_dispatchable(&self) -> bool {
        self.dispatchable && self.progress.waiting_on.is_none()
    }

    /// Refuses a row no provider reply can be about by its key alone: one
    /// held or inherited, or one waiting behind a duplicate without a send
    /// of its own.
    pub fn require_reportable(&self) -> Result<(), Error> {
        let waiting_unsent = self.progress.waiting_on.is_some() && self.claims == 0;
        if !self.dispatchable || waiting_unsent {
            return Err(Error::EffectDispatchHeld { effect: self.id });
        }
        Ok(())
    }
}

pub fn encode_effect(record: &EffectRecord) -> StoredCell {
    let EffectRecord {
        id,
        intent:
            EffectIntent {
                destination,
                operation,
                payload,
                max_sends,
            },
        origin,
        origin_clock,
        origin_incarnation,
        state,
        claims,
        progress,
        dispatchable,
        released,
    } = record;
    EffectRow {
        id: *id,
        destination: *destination,
        operation: *operation,
        payload: payload.cell(),
        inputs: payload.inputs().to_vec(),
        released: *released || state.is_terminal() || progress.disposition.parked(),
        max_sends: *max_sends,
        origin: origin.get(),
        origin_clock: *origin_clock,
        claims: *claims,
        progress: *progress,
        dispatchable: *dispatchable,
        state: state.fields(),
        origin_incarnation: origin_incarnation.get(),
    }
    .cell()
}

pub fn decode_effect(fields: &StoredCell) -> Result<EffectRecord, Error> {
    let EffectRow {
        id,
        destination,
        operation,
        payload,
        inputs,
        released,
        max_sends,
        origin,
        origin_clock,
        claims,
        progress,
        dispatchable,
        state,
        origin_incarnation,
    } = EffectRow::decode(fields)?;
    Ok(EffectRecord {
        id,
        released,
        intent: EffectIntent {
            destination,
            operation,
            payload: EffectPayload::of_cell(payload, inputs),
            max_sends,
        },
        origin: BranchId::new(origin),
        origin_clock,
        origin_incarnation: HomeIncarnation::new(origin_incarnation),
        claims,
        progress,
        dispatchable,
        state: EffectState::from_fields(state)?,
    })
}

pub fn effect_key(id: u64) -> RowKey {
    RowKey::system(
        SystemCluster::Effects,
        EntityId::new(TableId::new(0), id, 0),
        SchemaAspectId::new(0),
    )
}
