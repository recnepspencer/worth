//! Correlation evidence is issued by the Home that controls dispatch.
use worth_id::{BranchId, HomeId, HomeIncarnation};
use worth_relational::{effect_key, DbRoot, Error, IdempotencyKey, LoggedWrite, RootDelta};

/// Correlates an authenticated provider reply. Issued only at the
/// provider boundary, before I/O. This is never permission to send.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectPin {
    pub(crate) key: IdempotencyKey,
    pub(crate) branch: BranchId,
    pub(crate) incarnation: HomeIncarnation,
    pub(crate) effect: u64,
    pub(crate) generation: u64,
    // A lookup can correlate a completion, but can never attest which
    // generations a provider closed. Only an admitted call carries coverage.
    pub(crate) revision: Option<u64>,
}
impl EffectPin {
    pub fn effect(&self) -> u64 {
        self.effect
    }
    pub(crate) fn new(home: HomeId, row: &worth_relational::EffectRecord) -> Self {
        Self {
            key: row.intent().key(home),
            branch: row.origin(),
            incarnation: row.origin_incarnation(),
            effect: row.id(),
            generation: row.generation(),
            revision: Some(row.revision()),
        }
    }
}

/// Refuses a report whose pin does not name `record` in `home`.
///
/// The row need not be able to send. One that sent, was withdrawn and came
/// back by redo waits behind the key's new owner, and a confirmation of its
/// send is the evidence that must stop that owner.
pub(crate) fn check_pin(
    record: &worth_relational::EffectRecord,
    home: HomeId,
    pin: &EffectPin,
) -> Result<(), Error> {
    let answers = pin.key == record.intent().key(home)
        && pin.effect == record.id()
        && pin.branch == record.origin()
        && pin.incarnation == record.origin_incarnation();
    if answers {
        Ok(())
    } else {
        Err(Error::EffectPinMismatch { effect: pin.effect })
    }
}

/// Whether effect `id`'s ledger row is held with its payload cold: pages
/// that read no blobs check the row, and what is checked against it, only
/// when its blob can be read.
pub(super) fn cold(root: &DbRoot, id: u64) -> Result<bool, Error> {
    let row = root.home_rows.get(&effect_key(id))?;
    Ok(row.is_some_and(|row| row.cell().fields().is_err()))
}

pub(super) fn record(root: &DbRoot, id: u64) -> Result<worth_relational::EffectRecord, Error> {
    let row = root
        .home_rows
        .get(&effect_key(id))?
        .ok_or(Error::UnknownEffect(id))?;
    worth_relational::decode_effect(row.cell())
}

pub(super) fn rewrite(record: &worth_relational::EffectRecord) -> RootDelta {
    rewrite_with(record, Vec::new())
}

pub(super) fn rewrite_with(
    record: &worth_relational::EffectRecord,
    mut writes: Vec<LoggedWrite>,
) -> RootDelta {
    writes.push(LoggedWrite::authored(
        effect_key(record.id()),
        Some(worth_relational::encode_effect(record)),
    ));
    writes.sort_by_key(|write| write.key);
    RootDelta::Home {
        writes,
        effects: Vec::new(),
    }
}
