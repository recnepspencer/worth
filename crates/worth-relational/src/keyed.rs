//! Tracked lookup and retirement of durable keyed receipts.
use crate::commit::{DbRoot, RootDelta, Tx};
use crate::kernel::{admit_key, raised, retires, KeyAdmission, UNBOUNDED};
use crate::rows::{
    KeyedReceiptRow, LoggedWrite, RetentionRow, RowKey, Scope, SystemCluster, PRESENCE,
};
use crate::{Error, ReplayEffects};
use worth_id::{EntityId, SchemaAspectId, Stamp, TableId};
use worth_value::{Timestamp, Value};

pub const NEVER_RETIRED: Timestamp = Timestamp::from_unix_micros(UNBOUNDED);
const WATERMARK: SchemaAspectId = SchemaAspectId::new(1);

pub enum KeyDecision {
    Run,
    Conflict,
    IdempotencyUnknown,
    Replayed {
        stamp: Stamp,
        issued: Timestamp,
        effects: ReplayEffects,
    },
}

pub fn retention_watermark(fields: &[Value]) -> Result<Timestamp, Error> {
    RetentionRow::decode(fields).map(|row| row.watermark)
}

pub fn validate_keyed_row(key: &RowKey, fields: &[Value]) -> Result<(), Error> {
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

/// The retention watermark a watermark row holds; an unreadable one is
/// no watermark.
fn watermark_of(fields: Option<&[Value]>) -> Option<Timestamp> {
    retention_watermark(fields?).ok()
}

/// Whether a receipt row was issued before `mark`; an unreadable receipt
/// is never retired, so it keeps answering its key as a conflict.
fn issued_before(fields: &[Value], mark: Timestamp) -> bool {
    match KeyedReceiptRow::decode(fields) {
        Ok(KeyedReceiptRow { issued, .. }) => retires(issued.unix_micros(), mark.unix_micros()),
        Err(_) => false,
    }
}

impl Tx {
    pub fn decide_key(
        &mut self,
        key: RowKey,
        principal: EntityId,
        issued: Timestamp,
        digest: [u8; 32],
        required: Option<(worth_authz::Ability, EntityId)>,
    ) -> Result<KeyDecision, Error> {
        let found = self.home.get(&key)?;
        let watermark = self.home.get(&watermark_key())?;
        let mark = watermark_of(watermark.as_deref()).map(Timestamp::unix_micros);
        let admission = admit_key(found.is_some(), issued.unix_micros(), mark);
        if let (KeyAdmission::Answer, Some(fields)) = (admission, found) {
            let view = self.view()?;
            view.require_on_branch(worth_authz::Ability::Enter)?;
            view.require_on_branch(worth_authz::Ability::Commit)?;
            if let Some((ability, entity)) = required {
                let target = worth_authz::GrantTarget::Entity(entity);
                if !view.permits(ability, target)? {
                    return Err(Error::Authz(worth_authz::Error::MissingRight {
                        principal,
                        ability,
                        target,
                    }));
                }
            }
            let stamp = self.home.base().get(&key)?.map(|row| row.stamp());
            return Ok(match (KeyedReceiptRow::decode(&fields), stamp) {
                (
                    Ok(KeyedReceiptRow {
                        principal: recorded,
                        bound,
                        issued,
                        effects,
                    }),
                    Some(stamp),
                ) if recorded == principal && bound == digest => KeyDecision::Replayed {
                    stamp,
                    issued,
                    effects: ReplayEffects {
                        branch: self.branch,
                        rows: effects
                            .into_iter()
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
                },
                _ => KeyDecision::Conflict,
            });
        }
        if admission == KeyAdmission::Unknown {
            return Ok(KeyDecision::IdempotencyUnknown);
        }

        Ok(KeyDecision::Run)
    }
    pub fn record_keyed_receipt(
        &mut self,
        key: RowKey,
        principal: EntityId,
        issued: Timestamp,
        digest: [u8; 32],
    ) -> Result<(), Error> {
        let receipt = KeyedReceiptRow {
            principal,
            bound: digest,
            issued,
            effects: Vec::new(),
        };
        self.home.put(key, receipt.cell())
    }
}
impl DbRoot {
    pub fn watermark(&self) -> Result<Option<Timestamp>, Error> {
        let row = self.home_rows.get(&watermark_key())?;
        Ok(watermark_of(row.as_ref().map(|row| row.cell().as_ref())))
    }
    pub fn retire_receipts(&self, before: Timestamp) -> Result<(RootDelta, usize), Error> {
        let mark = watermark_of(
            self.home_rows
                .get(&watermark_key())?
                .as_ref()
                .map(|row| row.cell().as_ref()),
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
        Ok((
            RootDelta::Home {
                writes,
                effects: Vec::new(),
            },
            retired,
        ))
    }
}
