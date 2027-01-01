//! The keyed-run rows: a run's receipt, with the effects its commit sent,
//! and the retention watermark below which receipts may have been retired.

use super::{
    super::cell::{cell, StoredCell},
    super::key::{SystemCluster, PRESENCE},
    LoggedWrite,
};
use crate::Error;
use worth_authz::SignedAction;
use worth_id::{CommitId, EntityId};
use worth_value::{RawBytes, Timestamp, Value};

/// A keyed run's receipt: who ran it, the digest it is bound to, when the caller first issued
/// it, and the ledger ids of the effects its own commit enqueued — recorded as that commit is
/// applied, so the receipt and its effects land, replay and retire as one row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct KeyedReceiptRow {
    pub(crate) principal: EntityId,
    pub(crate) bound: [u8; 32],
    pub(crate) issued: Timestamp,
    pub(crate) signed: Option<(SignedAction, Option<CommitId>)>,
    pub(crate) made: RawBytes,
    // The cell stamp supplies the first effect LSN. Ordinals are local to that position.
    pub(crate) first_ordinal: u64,
    pub(crate) effect_count: u64,
}

const BAD: Error = Error::Corrupt("keyed run receipt");

impl KeyedReceiptRow {
    pub(crate) fn cell(self) -> StoredCell {
        let mut fields = vec![
            Value::Entity(self.principal),
            Value::Bytes(RawBytes::from_array(&self.bound)),
            Value::Timestamp(self.issued),
        ];
        if let Some((action, commit)) = self.signed {
            fields.extend([
                Value::UInt(if commit.is_some() { 1 } else { 2 }),
                Value::Bytes(RawBytes::from_array(&action.digest)),
                Value::Entity(action.subject),
                Value::text(action.name),
                Value::UInt(action.version.into()),
            ]);
            if let Some(id) = commit {
                fields.push(Value::Bytes(RawBytes::from_array(&id.to_bytes())));
            }
        } else {
            fields.push(Value::UInt(0));
        }
        fields.extend([
            Value::Bytes(self.made),
            Value::UInt(self.first_ordinal),
            Value::UInt(self.effect_count),
        ]);
        cell(fields)
    }
    pub(crate) fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let row = Self::logged(cell)?;
        if matches!(row.signed, Some((_, None))) {
            return Err(BAD);
        }
        Ok(row)
    }
    fn logged(cell: &StoredCell) -> Result<Self, Error> {
        let [Value::Entity(principal), Value::Bytes(bound), Value::Timestamp(issued), Value::UInt(tag), rest @ ..] =
            cell.fields()?
        else {
            return Err(BAD);
        };
        let (signed, tail) = match (*tag, rest) {
            (0, _) => (None, rest),
            (
                1 | 2,
                [Value::Bytes(digest), Value::Entity(subject), Value::Text(name), Value::UInt(version), tail @ ..],
            ) if *issued == Timestamp::from_unix_micros(crate::kernel::UNBOUNDED)
                && !name.is_empty() =>
            {
                let action = SignedAction {
                    name: name.to_string(),
                    version: u16::try_from(*version).map_err(|_| BAD)?,
                    subject: *subject,
                    digest: digest.as_bytes().try_into().map_err(|_| BAD)?,
                };
                if *tag == 2 {
                    (Some((action, None)), tail)
                } else {
                    let [Value::Bytes(id), ids @ ..] = tail else {
                        return Err(BAD);
                    };
                    (
                        Some((
                            action,
                            Some(CommitId::from_bytes(
                                id.as_bytes().try_into().map_err(|_| BAD)?,
                            )),
                        )),
                        ids,
                    )
                }
            }
            _ => return Err(BAD),
        };
        let [Value::Bytes(made), Value::UInt(first_ordinal), Value::UInt(effect_count)] = tail
        else {
            return Err(BAD);
        };
        if first_ordinal
            .checked_add(*effect_count)
            .is_none_or(|end| end > 1 << 16)
        {
            return Err(BAD);
        }
        Ok(Self {
            principal: *principal,
            bound: bound.as_bytes().try_into().map_err(|_| BAD)?,
            issued: *issued,
            signed,
            made: made.clone(),
            first_ordinal: *first_ordinal,
            effect_count: *effect_count,
        })
    }
    /// Signed merges alone need a graph identity, known at staging, before WAL placement.
    pub(crate) fn bind_merge(
        writes: &mut [LoggedWrite],
        mut signed: Option<(&SignedAction, EntityId, CommitId)>,
        count: usize,
    ) -> Result<(), Error> {
        for write in writes {
            if write.key.cluster() != SystemCluster::KeyedRuns.id()
                || write.key.aspect() != PRESENCE
            {
                continue;
            }
            let Some(after) = &write.after else { continue };
            let mut row = Self::logged(after)?;
            if row.first_ordinal + row.effect_count > worth_id::usize_to_u64(count) {
                return Err(BAD);
            }
            if let Some((action, id)) = &mut row.signed {
                let (admitted, actor, commit) = signed.take().ok_or(BAD)?;
                if action != admitted || actor != row.principal || id.is_some_and(|id| id != commit)
                {
                    return Err(BAD);
                }
                *id = Some(commit);
                write.after = Some(row.cell());
            }
        }
        if signed.is_some() {
            return Err(BAD);
        }
        Ok(())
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
