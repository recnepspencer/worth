//! Keyed runs: an action run at most once per `(branch, key)`, bound to
//! the principal that ran it and to its request. The receipt is a home row
//! written in the action's own commit, so it is decided at the same fence
//! and no undo of the branch rewinds it; a retry answers from the receipt.
//! Receipts issued before the durable retention watermark may have been
//! retired, so a key that old with no receipt is answered as unknown.

use std::collections::BTreeSet;
use std::sync::Mutex;

use sha2::{Digest, Sha256};
use worth_id::{BranchId, EntityId, SchemaAspectId, Stamp, TableId};
use worth_value::{InlineBytes, Timestamp, Value};

use super::{key_entities, CommitOutcome, Home, Receipt};
use crate::commit::{RootDelta, Tx};
use crate::rows::{cell, LoggedWrite, RowKey, Scope, SystemCluster, PRESENCE};
use crate::{ConflictReason, Error};

/// How many times a run whose read set moved is re-run before the fence
/// conflict is answered.
const ATTEMPTS: usize = 8;

/// The aspect of the keyed-run cluster's watermark row.
const WATERMARK: SchemaAspectId = SchemaAspectId::new(1);

/// One keyed request: who runs it, under which key, the caller's digest of
/// its payload, and when the caller first issued it.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyedRun {
    pub branch: BranchId,
    pub principal: EntityId,
    pub key: [u8; 32],
    pub request: [u8; 32],
    pub issued: Timestamp,
}

/// What became of a keyed run. A refusal that proves nothing happened is
/// the `Err` of [`Home::run_with_key`] instead, and leaves the key unused.
#[derive(Debug)]
pub enum KeyedOutcome<R> {
    /// This call ran the action and committed it with the receipt.
    Executed(R, Receipt),
    /// An earlier run of the same principal and request committed; its
    /// receipt row carries `stamp`.
    Replayed { stamp: Stamp, issued: Timestamp },
    /// A run of the same key is executing now in this home.
    InFlight,
    /// The key was used by another principal or for another request.
    Conflict,
    /// The commit reached the WAL but its outcome is left to recovery.
    Indeterminate(Error),
    /// No receipt answers the key, but it was issued before the retention
    /// watermark, so a retired receipt may once have.
    IdempotencyUnknown,
}

impl KeyedOutcome<()> {
    /// This outcome carrying `answer`, the executed action's result.
    fn answered<R>(self, answer: Option<R>) -> Result<KeyedOutcome<R>, Error> {
        Ok(match self {
            Self::Executed((), receipt) => {
                KeyedOutcome::Executed(answer.ok_or(Error::Poisoned)?, receipt)
            }
            Self::Replayed { stamp, issued } => KeyedOutcome::Replayed { stamp, issued },
            Self::InFlight => KeyedOutcome::InFlight,
            Self::Conflict => KeyedOutcome::Conflict,
            Self::Indeterminate(error) => KeyedOutcome::Indeterminate(error),
            Self::IdempotencyUnknown => KeyedOutcome::IdempotencyUnknown,
        })
    }
}

/// Keys of the runs executing now.
#[derive(Default)]
pub(crate) struct InFlight(Mutex<BTreeSet<(BranchId, [u8; 32])>>);

struct Claim<'a> {
    set: &'a InFlight,
    key: (BranchId, [u8; 32]),
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if let Ok(mut set) = self.set.0.lock() {
            set.remove(&self.key);
        }
    }
}

impl InFlight {
    fn claim(&self, key: (BranchId, [u8; 32])) -> Result<Option<Claim<'_>>, Error> {
        let fresh = self.0.lock().map_err(|_| Error::Poisoned)?.insert(key);
        Ok(fresh.then_some(Claim { set: self, key }))
    }
}

fn run_key(branch: BranchId, key: [u8; 32]) -> RowKey {
    let digest: [u8; 32] = Sha256::new()
        .chain_update(branch.get().to_le_bytes())
        .chain_update(key)
        .finalize()
        .into();
    let (entity, item) = key_entities(digest);
    RowKey::system(Scope::Home, SystemCluster::KeyedRuns, entity, PRESENCE).with_item(item)
}

fn watermark_key() -> RowKey {
    RowKey::system(
        Scope::Home,
        SystemCluster::KeyedRuns,
        EntityId::new(TableId::new(0), 0, 0),
        WATERMARK,
    )
}

fn bytes(value: &[u8; 32]) -> Value {
    Value::Bytes(InlineBytes::from_array(value))
}

/// The digest a receipt binds: the principal, the caller's request digest
/// and every precondition the action stated.
fn bound(run: &KeyedRun, tx: &Tx) -> Result<[u8; 32], Error> {
    Ok(Sha256::new()
        .chain_update(run.principal.table().get().to_le_bytes())
        .chain_update(run.principal.slot().to_le_bytes())
        .chain_update(run.principal.generation().to_le_bytes())
        .chain_update(run.request)
        .chain_update(tx.expectation_digest()?)
        .finalize()
        .into())
}

fn watermark_of(fields: Option<&[Value]>) -> Option<Timestamp> {
    match fields {
        Some([Value::Timestamp(at)]) => Some(*at),
        _ => None,
    }
}

impl Home {
    /// Runs `action` as `run.principal` at most once per `run.key` on
    /// `run.branch`. A retry by the same principal for the same request
    /// replays; any other use of the key conflicts. The action may run more
    /// than once when a concurrent commit moved what it read.
    pub fn run_with_key<R>(
        &self,
        run: KeyedRun,
        mut action: impl FnMut(&mut Tx) -> Result<R, Error>,
    ) -> Result<KeyedOutcome<R>, Error> {
        let mut answer = None;
        let outcome = self.run_keyed(run, &mut |tx| {
            answer = Some(action(tx)?);
            Ok(())
        })?;
        outcome.answered(answer)
    }

    fn run_keyed(
        &self,
        run: KeyedRun,
        action: &mut dyn FnMut(&mut Tx) -> Result<(), Error>,
    ) -> Result<KeyedOutcome<()>, Error> {
        let Some(_claim) = self.shared.keyed.claim((run.branch, run.key))? else {
            return Ok(KeyedOutcome::InFlight);
        };
        let key = run_key(run.branch, run.key);
        for _ in 0..ATTEMPTS {
            let mut tx = self.begin_as(run.branch, run.principal)?;
            let receipt = tx.home.get(&key)?;
            if receipt
                .as_ref()
                .is_some_and(|fields| fields.first() != Some(&Value::Entity(run.principal)))
            {
                return Ok(KeyedOutcome::Conflict);
            }
            let answer = action(&mut tx);
            let digest = bound(&run, &tx)?;
            if let Some(fields) = receipt {
                let stamp = tx.home.base().get(&key)?.map(|row| row.stamp());
                return Ok(match (fields.get(1..3), stamp) {
                    (Some([found, Value::Timestamp(issued)]), Some(stamp))
                        if *found == bytes(&digest) =>
                    {
                        KeyedOutcome::Replayed {
                            stamp,
                            issued: *issued,
                        }
                    }
                    _ => KeyedOutcome::Conflict,
                });
            }
            let watermark = tx.home.get(&watermark_key())?;
            if watermark_of(watermark.as_deref()).is_some_and(|mark| run.issued < mark) {
                return Ok(KeyedOutcome::IdempotencyUnknown);
            }
            answer?;
            let fields = vec![
                Value::Entity(run.principal),
                bytes(&digest),
                Value::Timestamp(run.issued),
            ];
            tx.home.put(key, cell(fields))?;
            match self.commit(tx) {
                CommitOutcome::Committed(receipt) => {
                    return Ok(KeyedOutcome::Executed((), receipt))
                }
                CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
                | CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::WriteWrite)) => {}
                CommitOutcome::ProvenNoEffect(refused) => return Err(refused),
                CommitOutcome::Indeterminate(error) => {
                    return Ok(KeyedOutcome::Indeterminate(error))
                }
            }
        }
        Err(Error::Conflict(ConflictReason::ReadSetChanged))
    }

    /// The durable watermark below which keyed receipts may be retired.
    pub fn idempotency_retention_watermark(&self) -> Result<Option<Timestamp>, Error> {
        let root = self.root()?;
        let row = root.home_rows.get(&watermark_key())?;
        Ok(watermark_of(row.as_ref().map(|row| &row.cell()[..])))
    }

    /// Retires every keyed receipt issued before `before` and raises the
    /// retention watermark to it; the watermark never falls. Answers how
    /// many receipts were retired.
    pub fn retire_keyed_runs(&self, before: Timestamp) -> Result<usize, Error> {
        let mut retired = 0;
        self.moved(|root| {
            let mark = watermark_of(
                root.home_rows
                    .get(&watermark_key())?
                    .as_ref()
                    .map(|row| &row.cell()[..]),
            );
            let mark = mark.map_or(before, |mark| mark.max(before));
            let mut writes = vec![LoggedWrite::authored(
                watermark_key(),
                Some(cell(vec![Value::Timestamp(mark)])),
            )];
            let range = RowKey::cluster_range(Scope::Home, SystemCluster::KeyedRuns.id());
            root.home_rows.scan(&range, |key, row| {
                if key.aspect() == PRESENCE
                    && matches!(row.cell().get(2), Some(Value::Timestamp(at)) if at < &mark)
                {
                    writes.push(LoggedWrite::authored(*key, None));
                }
            })?;
            retired = writes.len() - 1;
            Ok(RootDelta::Home {
                writes,
                effects: Vec::new(),
            })
        })?;
        Ok(retired)
    }
}
