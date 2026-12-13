//! Keyed runs: an action run at most once per `(branch, key)`, bound to
//! the principal that ran it and to its request. The receipt is a home row
//! written in the action's own commit, so it is decided at the same fence
//! and no undo of the branch rewinds it; a retry answers from the receipt,
//! which also records the ledger ids of the effects the run's commit sent.
//! Receipts issued before the durable retention watermark may have been
//! retired, so a key that old with no receipt is answered as unknown.

use std::collections::BTreeSet;
use std::sync::Mutex;

use worth_id::{BranchId, Derivation, Domain, EntityId, SchemaAspectId, Stamp, TableId};
use worth_value::{Timestamp, Value};

use super::{CommitOutcome, Home, Receipt};
use crate::commit::{expectation_digest, Expectation, RootDelta, Tx};
use crate::kernel::{admit_key, raised, retires, KeyAdmission, UNBOUNDED};
use crate::lifecycle::{admit, KeyedRunOp, RetireKeyedRunsOp};
use crate::rows::{
    key_entities, KeyedReceiptRow, LoggedWrite, RetentionRow, RowKey, Scope, SystemCluster,
    PRESENCE,
};
use crate::{ConflictReason, Error, ReplayEffects};

/// How many times a run whose read set moved is re-run before the fence
/// conflict is answered.
const ATTEMPTS: usize = 8;

/// The aspect of the keyed-run cluster's watermark row.
const WATERMARK: SchemaAspectId = SchemaAspectId::new(1);

/// One keyed request: who runs it, under which key, the caller's digest of
/// its payload, when the caller first issued it, and the preconditions it
/// states. Everything a retry is compared on is here, so a replay or a
/// conflict is decided without running the action.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyedRun {
    branch: BranchId,
    principal: EntityId,
    key: [u8; 32],
    request: [u8; 32],
    issued: Timestamp,
    expectations: Vec<Expectation>,
    required: Option<(worth_authz::Ability, EntityId)>,
}

impl KeyedRun {
    /// The issue instant of a key that is never retired: it lies past
    /// every retention watermark.
    pub const NEVER_RETIRED: Timestamp = Timestamp::from_unix_micros(UNBOUNDED);

    pub fn new(
        branch: BranchId,
        principal: EntityId,
        key: [u8; 32],
        request: [u8; 32],
        issued: Timestamp,
    ) -> Self {
        Self {
            branch,
            principal,
            key,
            request,
            issued,
            expectations: Vec::new(),
            required: None,
        }
    }

    /// A typed action checks its declared right on the receipt snapshot too.
    pub fn requiring(mut self, right: Option<(worth_authz::Ability, EntityId)>) -> Self {
        self.required = right;
        self
    }

    /// Commits only if `entity`'s newest stamp is `stamp`, as
    /// [`Tx::expect_stamp`] states it; part of what the key is bound to.
    pub fn expect_stamp(mut self, entity: EntityId, stamp: Option<Stamp>) -> Self {
        self.expectations.push(Expectation::Stamp { entity, stamp });
        self
    }

    /// Commits only if `aspect` of `entity` holds exactly the cell
    /// `expected`, as [`Tx::expect_cell`] states it; part of what the key
    /// is bound to.
    pub fn expect_cell(
        mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        expected: Vec<Value>,
    ) -> Self {
        self.expectations.push(Expectation::Cell {
            entity,
            aspect,
            expected,
        });
        self
    }
}

/// What became of a keyed run. A refusal that proves nothing happened is
/// the `Err` of [`Home::run_with_key`] instead, and leaves the key unused.
#[derive(Debug)]
pub enum KeyedOutcome<R> {
    /// This call ran the action and committed it with the receipt.
    Executed(R, Receipt),
    /// An earlier run of the same principal and request committed; its
    /// receipt row carries `stamp` and the ledger ids of the effects that
    /// run's commit sent.
    Replayed {
        stamp: Stamp,
        issued: Timestamp,
        effects: ReplayEffects,
    },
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
            Self::Replayed {
                stamp,
                issued,
                effects,
            } => KeyedOutcome::Replayed {
                stamp,
                issued,
                effects,
            },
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
        // Only the inserter may construct a guard: dropping it removes the key.
        Ok(fresh.then(|| Claim { set: self, key }))
    }
}

fn run_key(branch: BranchId, key: [u8; 32]) -> RowKey {
    let digest = Derivation::new(Domain::KeyedRun)
        .fixed(&branch.get().to_le_bytes())
        .fixed(&key)
        .finish();
    let (entity, item) = key_entities(digest);
    RowKey::system(SystemCluster::KeyedRuns, entity, PRESENCE).with_item(item)
}

fn watermark_key() -> RowKey {
    RowKey::system(
        SystemCluster::KeyedRuns,
        EntityId::new(TableId::new(0), 0, 0),
        WATERMARK,
    )
}

/// The digest a receipt binds: the principal, the caller's request digest
/// and every precondition the run states.
fn bound(run: &KeyedRun) -> Result<[u8; 32], Error> {
    Ok(Derivation::new(Domain::KeyedReceipt)
        .fixed(&run.principal.table().get().to_le_bytes())
        .fixed(&run.principal.slot().to_le_bytes())
        .fixed(&run.principal.generation().to_le_bytes())
        .fixed(&run.request)
        .fixed(&expectation_digest(&run.expectations)?)
        .finish())
}

/// The retention watermark a watermark row holds; an unreadable one is
/// no watermark.
fn watermark_of(fields: Option<&[Value]>) -> Option<Timestamp> {
    let RetentionRow { watermark } = RetentionRow::decode(fields?).ok()?;
    Some(watermark)
}

/// Whether a receipt row was issued before `mark`; an unreadable receipt
/// is never retired, so it keeps answering its key as a conflict.
fn issued_before(fields: &[Value], mark: Timestamp) -> bool {
    match KeyedReceiptRow::decode(fields) {
        Ok(KeyedReceiptRow { issued, .. }) => retires(issued.unix_micros(), mark.unix_micros()),
        Err(_) => false,
    }
}

impl Home {
    /// Runs `action` as `run.principal` at most once per `run.key` on
    /// `run.branch`, under the run's preconditions. A retry by the same
    /// principal for the same request replays; any other use of the key
    /// conflicts. Both, and a key older than the retention watermark, are
    /// answered from the receipt without running `action`, which runs again
    /// only when a concurrent commit moved what it read. A refusal of
    /// `action` is returned as it was raised, in the caller's error type.
    pub fn run_with_key<R, E: From<Error>>(
        &self,
        run: KeyedRun,
        mut action: impl FnMut(&mut Tx) -> Result<R, E>,
    ) -> Result<KeyedOutcome<R>, E> {
        let mut answer = None;
        let outcome = self.run_keyed::<E>(run, &mut |tx| {
            answer = Some(action(tx)?);
            Ok(())
        })?;
        Ok(outcome.answered(answer)?)
    }

    fn run_keyed<E: From<Error>>(
        &self,
        run: KeyedRun,
        action: &mut dyn FnMut(&mut Tx) -> Result<(), E>,
    ) -> Result<KeyedOutcome<()>, E> {
        // Admitted before the key is claimed: a closing home answers
        // `HomeClosed`, never `InFlight`, and claims nothing.
        let pass = admit::<KeyedRunOp>(&self.shared.admission)?;
        let Some(_claim) = self.shared.keyed.claim((run.branch, run.key))? else {
            return Ok(KeyedOutcome::InFlight);
        };
        let key = run_key(run.branch, run.key);
        for _ in 0..ATTEMPTS {
            let mut tx = self.begin_tx(&pass, run.branch, Some(run.principal))?;
            let digest = bound(&run)?;
            let found = tx.home.get(&key)?;
            let watermark = tx.home.get(&watermark_key())?;
            let mark = watermark_of(watermark.as_deref()).map(Timestamp::unix_micros);
            let admission = admit_key(found.is_some(), run.issued.unix_micros(), mark);
            if let (KeyAdmission::Answer, Some(fields)) = (admission, found) {
                let view = tx.view()?;
                view.require_on_branch(worth_authz::Ability::Enter)?;
                view.require_on_branch(worth_authz::Ability::Commit)?;
                if let Some((ability, entity)) = run.required {
                    let target = worth_authz::GrantTarget::Entity(entity);
                    if !view.permits(ability, target)? {
                        return Err(Error::Authz(worth_authz::Error::MissingRight {
                            principal: run.principal,
                            ability,
                            target,
                        })
                        .into());
                    }
                }
                let stamp = tx.home.base().get(&key)?.map(|row| row.stamp());
                return Ok(match (KeyedReceiptRow::decode(&fields), stamp) {
                    (
                        Ok(KeyedReceiptRow {
                            principal,
                            bound,
                            issued,
                            effects,
                        }),
                        Some(stamp),
                    ) if principal == run.principal && bound == digest => KeyedOutcome::Replayed {
                        stamp,
                        issued,
                        effects: ReplayEffects {
                            branch: run.branch,
                            rows: effects
                                .into_iter()
                                .map(|id| {
                                    let row = tx
                                        .base
                                        .home_rows
                                        .get(&crate::effects::effect_key(id))?
                                        .ok_or(Error::UnknownEffect(id))?;
                                    Ok::<_, Error>((id, row.cell().clone()))
                                })
                                .collect::<Result<_, _>>()?,
                        },
                    },
                    _ => KeyedOutcome::Conflict,
                });
            }
            if admission == KeyAdmission::Unknown {
                return Ok(KeyedOutcome::IdempotencyUnknown);
            }
            tx.expectations.extend(run.expectations.iter().cloned());
            action(&mut tx)?;
            // The commit's application records the effects it sends.
            let receipt = KeyedReceiptRow {
                principal: run.principal,
                bound: digest,
                issued: run.issued,
                effects: Vec::new(),
            };
            tx.home.put(key, receipt.cell())?;
            let fenced = tx.head_fenced();
            match self.commit_checked(&pass, tx, super::session::FenceCheck::Ordinary) {
                CommitOutcome::Committed(receipt) => {
                    return Ok(KeyedOutcome::Executed((), receipt))
                }
                CommitOutcome::ProvenNoEffect(Error::Conflict(
                    ConflictReason::ReadSetChanged | ConflictReason::WriteWrite,
                )) if !fenced => {}
                CommitOutcome::ProvenNoEffect(refused) => return Err(refused.into()),
                CommitOutcome::Indeterminate(error) => {
                    return Ok(KeyedOutcome::Indeterminate(error))
                }
            }
        }
        Err(Error::Conflict(ConflictReason::ReadSetChanged).into())
    }

    /// The durable watermark below which keyed receipts may be retired.
    pub fn idempotency_retention_watermark(&self) -> Result<Option<Timestamp>, Error> {
        let root = self.root()?;
        let row = root.home_rows.get(&watermark_key())?;
        Ok(watermark_of(row.as_ref().map(|row| row.cell().as_ref())))
    }

    /// Retires every keyed receipt issued before `before`, the effect ids
    /// it records with it, and raises the retention watermark to it; the
    /// watermark never falls. Answers how many receipts were retired.
    pub fn retire_keyed_runs(&self, before: Timestamp) -> Result<usize, Error> {
        let pass = admit::<RetireKeyedRunsOp>(&self.shared.admission)?;
        let mut retired = 0;
        self.moved(&pass, &[], |root, _| {
            let mark = watermark_of(
                root.home_rows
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
            root.home_rows.scan(&range, |key, row| {
                if key.aspect() == PRESENCE && issued_before(row.cell(), mark) {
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
