//! The keyed-run rows: a run's receipt, with the effects its commit sent,
//! and the retention watermark below which receipts may have been retired.

use std::borrow::Cow;

use worth_id::{BranchId, EntityId};
use worth_value::{InlineBytes, Timestamp, Value};

use super::super::cell::{cell, Cell};
use super::super::key::{SystemCluster, PRESENCE};
use super::LoggedWrite;
use crate::Error;

/// Operation-specific evidence retires with the receipt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum KeyedResult {
    Effects(Vec<u64>),
    Environment(BranchId),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct KeyedReceiptRow {
    pub(crate) principal: EntityId,
    pub(crate) bound: [u8; 32],
    pub(crate) issued: Timestamp,
    pub(crate) result: KeyedResult,
}

impl KeyedReceiptRow {
    pub(crate) fn cell(self) -> Cell {
        let mut fields = vec![
            Value::Entity(self.principal),
            Value::Bytes(InlineBytes::from_array(&self.bound)),
            Value::Timestamp(self.issued),
        ];
        match self.result {
            KeyedResult::Effects(ids) => {
                fields.extend(ids.into_iter().map(Value::UInt));
            }
            KeyedResult::Environment(branch) => {
                fields.extend([Value::Bool(true), Value::UInt(branch.get())]);
            }
        }
        cell(fields)
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        let refuse = || Error::Corrupt("keyed run receipt");
        let [Value::Entity(principal), Value::Bytes(bound), Value::Timestamp(issued), result @ ..] =
            fields
        else {
            return Err(refuse());
        };
        // Action results contain only unsigned effect IDs. A tagged
        // branch ID cannot be decoded as an effect, even for one effect.
        let result = match result {
            [Value::Bool(true), Value::UInt(id)] => KeyedResult::Environment(BranchId::new(*id)),
            effects => KeyedResult::Effects(
                effects
                    .iter()
                    .map(|effect| {
                        let Value::UInt(id) = effect else {
                            return Err(refuse());
                        };
                        Ok(*id)
                    })
                    .collect::<Result<_, _>>()?,
            ),
        };
        Ok(Self {
            principal: *principal,
            bound: bound.as_bytes().try_into().map_err(|_| refuse())?,
            issued: *issued,
            result,
        })
    }

    /// `writes` with every keyed receipt among them recording `effects`,
    /// the ledger ids the commit that writes them enqueues: a commit holds
    /// at most one keyed run, so every effect it sends is that run's.
    pub(crate) fn recording<'w>(
        writes: &'w [LoggedWrite],
        effects: &[u64],
    ) -> Result<Cow<'w, [LoggedWrite]>, Error> {
        let receipt = |write: &LoggedWrite| {
            write.key.cluster() == SystemCluster::KeyedRuns.id() && write.key.aspect() == PRESENCE
        };
        if effects.is_empty()
            || !writes
                .iter()
                .any(|write| receipt(write) && write.after.is_some())
        {
            return Ok(Cow::Borrowed(writes));
        }
        let mut recorded = writes.to_vec();
        for write in recorded.iter_mut().filter(|write| receipt(write)) {
            if let Some(after) = write.after.take() {
                let mut row = Self::decode(&after)?;
                let KeyedResult::Effects(ids) = &mut row.result else {
                    return Err(Error::Corrupt("environment receipt with effects"));
                };
                *ids = effects.to_vec();
                write.after = Some(row.cell());
            }
        }
        Ok(Cow::Owned(recorded))
    }
}

/// The retention watermark of keyed receipts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RetentionRow {
    pub(crate) watermark: Timestamp,
}

impl RetentionRow {
    pub(crate) fn cell(self) -> Cell {
        let Self { watermark } = self;
        cell(vec![Value::Timestamp(watermark)])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match *fields {
            [Value::Timestamp(watermark)] => Ok(Self { watermark }),
            _ => Err(Error::Corrupt("keyed run watermark")),
        }
    }
}
