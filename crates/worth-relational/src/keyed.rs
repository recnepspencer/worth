//! Tracked lookup and retirement of durable keyed receipts.
use crate::{
    commit::{DbRoot, RootDelta, Tx},
    kernel::{admit_key, decide_write, raised, retires, KeyAdmission, WriteDecision, UNBOUNDED},
    rows::{
        Atom, KeyedReceiptRow, LoggedWrite, RetentionRow, RowKey, Scope, StoredCell, SystemCluster,
        PRESENCE,
    },
    Error, ReplayEffects,
};
use worth_id::{EntityId, SchemaAspectId, Stamp, TableId};
use worth_value::Timestamp;

pub const NEVER_RETIRED: Timestamp = Timestamp::from_unix_micros(UNBOUNDED);
const WATERMARK: SchemaAspectId = SchemaAspectId::new(1);

pub enum KeyDecision {
    Run,
    Conflict,
    Foreign,
    Signed(worth_authz::SignedAction, worth_id::CommitId, Stamp),
    IdempotencyUnknown,
    Replayed {
        stamp: Stamp,
        issued: Timestamp,
        made: worth_value::RawBytes,
        effects: ReplayEffects,
    },
}

pub fn retention_watermark(fields: &StoredCell) -> Result<Timestamp, Error> {
    RetentionRow::decode(fields).map(|row| row.watermark)
}

pub fn validate_keyed_row(key: &RowKey, fields: &StoredCell) -> Result<(), Error> {
    match key.aspect().get() {
        0 => KeyedReceiptRow::decode(fields).map(drop),
        1 => retention_watermark(fields).map(drop),
        _ => Err(Error::Corrupt("keyed run aspect")),
    }
}

fn watermark_key() -> RowKey {
    RowKey::system(
        SystemCluster::KeyedRuns,
        EntityId::new(TableId::new(0), 0, 0),
        WATERMARK,
    )
}

/// The retention watermark a watermark row holds; an unreadable one is no watermark.
fn watermark_of(fields: Option<&StoredCell>) -> Option<Timestamp> {
    retention_watermark(fields?).ok()
}

/// Whether a receipt row was issued before `mark`; an unreadable receipt
/// is never retired, so it keeps answering its key as a conflict.
fn issued_before(fields: &StoredCell, mark: Timestamp) -> bool {
    match KeyedReceiptRow::decode(fields) {
        Ok(KeyedReceiptRow { issued, .. }) => retires(issued.unix_micros(), mark.unix_micros()),
        Err(_) => false,
    }
}

impl Tx {
    /// Without a key there is no receipt or watermark to read. A review
    /// still requires entry before comparing or disclosing the current head.
    pub fn decide_key(
        &mut self,
        request: Option<(RowKey, Timestamp, [u8; 32])>,
        principal: EntityId,
        required: Option<(worth_authz::Ability, EntityId)>,
        reviewed: Option<crate::BranchHead>,
    ) -> Result<KeyDecision, Error> {
        let found = if let Some((key, issued, _)) = request {
            let found = self.home.get(&key)?;
            let watermark = self.home.get(&watermark_key())?;
            let mark = watermark_of(watermark.as_ref()).map(Timestamp::unix_micros);
            if admit_key(found.is_some(), issued.unix_micros(), mark) == KeyAdmission::Unknown {
                return Ok(KeyDecision::IdempotencyUnknown);
            }
            found
        } else {
            None
        };
        if found.is_some() || reviewed.is_some() {
            let view = self.view()?;
            view.require_on_branch(worth_authz::Ability::Enter)?;
            view.require_on_branch(worth_authz::Ability::Commit)?;
            if let Some((ability, entity)) = required {
                let target = worth_authz::GrantTarget::Entity(entity);
                if !view.permits_acting(ability, target)? {
                    return Err(Error::Authz(worth_authz::Error::MissingRight {
                        principal,
                        ability,
                        target,
                    }));
                }
            }
        }
        let receipt = found.as_ref().map(KeyedReceiptRow::decode).transpose()?;
        if receipt
            .as_ref()
            .is_some_and(|row| row.principal != principal)
        {
            return Ok(KeyDecision::Foreign);
        }
        // Never consult the current head for a receipt, even on a conflict.
        let matches = receipt
            .as_ref()
            .zip(request)
            .is_some_and(|(row, (_, _, digest))| row.bound == digest);
        let current = receipt.is_none()
            && reviewed.is_none_or(|head| self.reference.token(self.base.home) == head);
        let row = match decide_write(receipt.is_some(), matches, current) {
            WriteDecision::Conflict => return Ok(KeyDecision::Conflict),
            WriteDecision::HeadMoved => {
                return Err(Error::HeadMoved {
                    branch: self.branch,
                    heads: reviewed
                        .map(|expected| Box::new((expected, self.reference.token(self.base.home)))),
                })
            }
            WriteDecision::Proceed => {
                if reviewed.is_some() {
                    self.fence_head();
                }
                return Ok(KeyDecision::Run);
            }
            WriteDecision::Replay => receipt.ok_or(Error::Corrupt("missing keyed receipt"))?,
        };
        let (key, _, _) = request.ok_or(Error::Corrupt("receipt without key"))?;
        let stamp = self
            .home
            .base()
            .get(&key)?
            .ok_or(Error::Corrupt("key without stamp"))?
            .stamp();
        if let Some((action, Some(id))) = row.signed {
            return Ok(KeyDecision::Signed(action, id, stamp));
        }
        Ok(KeyDecision::Replayed {
            stamp,
            issued: row.issued,
            made: row.made,
            effects: ReplayEffects {
                branch: self.branch,
                rows: (0..row.effect_count)
                    .map(|k| crate::commit::effect_id(stamp.seq().get(), row.first_ordinal + k))
                    .map(|id| {
                        let row = self
                            .base
                            .home_rows
                            .get(&crate::effects::effect_key(id))?
                            .ok_or(Error::UnknownEffect(id))?;
                        Ok::<_, Error>((id, row.cell().clone()))
                    })
                    .collect::<Result<_, _>>()?,
            },
        })
    }
    pub fn record_keyed_receipt(
        &mut self,
        key: RowKey,
        principal: EntityId,
        issued: Timestamp,
        digest: [u8; 32],
        made: Vec<u8>,
    ) -> Result<(), Error> {
        let receipt = KeyedReceiptRow {
            principal,
            bound: digest,
            issued,
            signed: self.governed.signed.clone().map(|a| (a, None)),
            made: worth_value::RawBytes::try_new(made)?,
            first_ordinal: 0,
            effect_count: worth_id::usize_to_u64(self.effects.len()),
        };
        self.home.put(key, receipt.cell())
    }
}
impl DbRoot {
    pub fn watermark(&self) -> Result<Option<Timestamp>, Error> {
        let row = self.home_rows.get(&watermark_key())?;
        Ok(watermark_of(row.as_ref().map(Atom::cell)))
    }
    pub fn retire_receipts(&self, before: Timestamp) -> Result<(RootDelta, usize), Error> {
        let mark = watermark_of(
            self.home_rows
                .get(&watermark_key())?
                .as_ref()
                .map(Atom::cell),
        );
        let mark = Timestamp::from_unix_micros(raised(
            mark.map(Timestamp::unix_micros),
            before.unix_micros(),
        ));
        let mut writes = vec![LoggedWrite::authored(
            watermark_key(),
            Some(RetentionRow { watermark: mark }.cell()),
        )];
        let range = RowKey::cluster_range(Scope::Home, SystemCluster::KeyedRuns.id());
        self.home_rows.scan(&range, |key, row| {
            if key.aspect() == PRESENCE && issued_before(row.cell(), mark) {
                writes.push(LoggedWrite::authored(*key, None));
            }
        })?;

        let retired = writes.len() - 1;
        Ok((RootDelta::transaction(Vec::new(), writes), retired))
    }
}
