//! The keyed-run rows: a run's receipt, with the effects its commit sent,
//! and the retention watermark below which receipts may have been retired.

use std::borrow::Cow;

use worth_id::EntityId;
use worth_value::{InlineBytes, Timestamp, Value};

use super::super::cell::{cell, StoredCell};
use super::super::key::{SystemCluster, PRESENCE};
use super::LoggedWrite;
use crate::Error;

/// A keyed run's receipt: who ran it, the digest it is bound to, when
/// the caller first issued it, and the ledger ids of the effects its own
/// commit enqueued — recorded as that commit is applied, so the receipt
/// and its effects land, replay and retire as one row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct KeyedReceiptRow {
    pub(crate) principal: EntityId,
    pub(crate) bound: [u8; 32],
    pub(crate) issued: Timestamp,
    pub(crate) effects: Vec<u64>,
}

impl KeyedReceiptRow {
    pub(crate) fn cell(self) -> StoredCell {
        let Self {
            principal,
            bound,
            issued,
            effects,
        } = self;
        let head = [
            Value::Entity(principal),
            Value::Bytes(InlineBytes::from_array(&bound)),
            Value::Timestamp(issued),
        ];
        cell(
            head.into_iter()
                .chain(effects.into_iter().map(Value::UInt))
                .collect(),
        )
    }

    pub(crate) fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        let refuse = || Error::Corrupt("keyed run receipt");
        let [Value::Entity(principal), Value::Bytes(bound), Value::Timestamp(issued), effects @ ..] =
            fields
        else {
            return Err(refuse());
        };
        let effects = (effects.iter())
            .map(|effect| {
                let Value::UInt(id) = effect else {
                    return Err(refuse());
                };
                Ok(*id)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            principal: *principal,
            bound: bound.as_bytes().try_into().map_err(|_| refuse())?,
            issued: *issued,
            effects,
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
                row.effects = effects.to_vec();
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
    pub(crate) fn cell(self) -> StoredCell {
        let Self { watermark } = self;
        cell(vec![Value::Timestamp(watermark)])
    }

    pub(crate) fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        match *fields {
            [Value::Timestamp(watermark)] => Ok(Self { watermark }),
            _ => Err(Error::Corrupt("keyed run watermark")),
        }
    }
}
