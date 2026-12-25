//! Keyed runs: an action run at most once per `(branch, key)`, bound to
//! the principal that ran it and to its request. The receipt is a home row
//! written in the action's own commit, so it is decided at the same fence
//! and no undo of the branch rewinds it; a retry answers from the receipt,
//! which also records the ledger ids of the effects the run's commit sent.
//! Receipts issued before the durable retention watermark may have been
//! retired, so a key that old with no receipt is answered as unknown.
//! A run may also be settled as a preview and published later: its receipt
//! is sealed into the previewed commit, and its key stays claimed until the
//! preview is published or dropped.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use worth_id::{BranchId, Derivation, Domain, EntityId, SchemaAspectId, Stamp};
use worth_value::{Timestamp, Value};

use super::{CommitOutcome, CommitPreview, Home, Receipt};
use worth_relational::KeyDecision;
use worth_relational::{admit, GatePass, KeyedRunOp, RetireKeyedRunsOp};
use worth_relational::{expectation_digest, Expectation, Tx};
use worth_relational::{key_entities, RowKey, SystemCluster, PRESENCE};
use worth_relational::{ConflictReason, Error, ReplayEffects};

/// How many times a run whose read set moved is re-run before the fence
/// conflict is answered.
const ATTEMPTS: usize = 8;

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
    pub const NEVER_RETIRED: Timestamp = worth_relational::NEVER_RETIRED;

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

/// What [`Home::preview_with_key`] came to: a refusal is its `Err` instead,
/// and leaves the key unused.
pub enum KeyedPreview<R> {
    /// The key is unused: the action ran and settled in memory, its receipt
    /// sealed with it. The key stays claimed until the preview is published
    /// or dropped, and is used only if it publishes.
    Settled(R, Box<CommitPreview>),
    /// The key alone answered, without running the action.
    Answered(KeyedOutcome<R>),
}

/// Keys of the runs executing now, and of settled previews not yet
/// published.
#[derive(Default)]
pub(crate) struct InFlight(Mutex<BTreeSet<(BranchId, [u8; 32])>>);

/// Holds one key: every other run of it answers [`KeyedOutcome::InFlight`]
/// until this is dropped.
pub(crate) struct Claim {
    set: Arc<InFlight>,
    key: (BranchId, [u8; 32]),
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut set) = self.set.0.lock() {
            set.remove(&self.key);
        }
    }
}

impl InFlight {
    fn claim(self: &Arc<Self>, key: (BranchId, [u8; 32])) -> Result<Option<Claim>, Error> {
        let fresh = self.0.lock().map_err(|_| Error::Poisoned)?.insert(key);
        // Only the inserter may construct a guard: dropping it removes the key.
        Ok(fresh.then(|| Claim {
            set: self.clone(),
            key,
        }))
    }
}

/// One attempt of a keyed run, not yet committed.
enum Attempt {
    /// The key was unused: the action's writes and the receipt.
    Drafted(Tx),
    Answered(KeyedOutcome<()>),
}

fn run_key(branch: BranchId, key: [u8; 32]) -> RowKey {
    let digest = Derivation::new(Domain::KeyedRun)
        .fixed(&branch.get().to_le_bytes())
        .fixed(&key)
        .finish();
    let (entity, item) = key_entities(digest);
    RowKey::system(SystemCluster::KeyedRuns, entity, PRESENCE).with_item(item)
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
        for _ in 0..ATTEMPTS {
            let tx = match self.attempt_keyed(&pass, &run, action)? {
                Attempt::Drafted(tx) => tx,
                Attempt::Answered(outcome) => return Ok(outcome),
            };
            let fenced = tx.head_fenced();
            match self.commit_checked(&pass, tx, super::publish::group::FenceCheck::Ordinary) {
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

    /// Decides `run`'s key on the branch head and, when nothing answers it,
    /// drafts `action` and the receipt in one transaction. The caller holds
    /// the key's claim.
    fn attempt_keyed<E: From<Error>>(
        &self,
        pass: &GatePass<KeyedRunOp>,
        run: &KeyedRun,
        action: &mut dyn FnMut(&mut Tx) -> Result<(), E>,
    ) -> Result<Attempt, E> {
        let key = run_key(run.branch, run.key);
        let mut tx = self.begin_tx(pass, run.branch, Some(run.principal))?;
        let digest = bound(run)?;
        let answered = match tx.decide_key(key, run.principal, run.issued, digest, run.required)? {
            KeyDecision::Run => None,
            KeyDecision::Conflict => Some(KeyedOutcome::Conflict),
            KeyDecision::IdempotencyUnknown => Some(KeyedOutcome::IdempotencyUnknown),
            KeyDecision::Replayed {
                stamp,
                issued,
                effects,
            } => Some(KeyedOutcome::Replayed {
                stamp,
                issued,
                effects,
            }),
        };
        if let Some(outcome) = answered {
            return Ok(Attempt::Answered(outcome));
        }
        tx.add_expectations(&run.expectations);
        action(&mut tx)?;
        // The commit's application records the effects it sends.
        tx.record_keyed_receipt(key, run.principal, run.issued, digest)?;
        Ok(Attempt::Drafted(tx))
    }

    /// Decides `run` as [`Home::run_with_key`] does, but settles its commit
    /// in memory instead of publishing it: [`CommitPreview::publish`] lands
    /// that settlement, receipt included, while the head it began on stands.
    /// `action` runs at most once, never again on a moved head.
    pub fn preview_with_key<R, E: From<Error>>(
        &self,
        run: KeyedRun,
        action: impl FnOnce(&mut Tx) -> Result<R, E>,
    ) -> Result<KeyedPreview<R>, E> {
        let pass = admit::<KeyedRunOp>(&self.shared.admission)?;
        let Some(claim) = self.shared.keyed.claim((run.branch, run.key))? else {
            return Ok(KeyedPreview::Answered(KeyedOutcome::InFlight));
        };
        let (mut action, mut answer) = (Some(action), None);
        let attempt = self.attempt_keyed::<E>(&pass, &run, &mut |tx| {
            let action = action.take().ok_or(Error::Poisoned)?;
            answer = Some(action(tx)?);
            Ok(())
        })?;
        Ok(match attempt {
            Attempt::Drafted(tx) => {
                let preview = self.preview_admitted(&pass, tx, Some(claim))?;
                KeyedPreview::Settled(answer.ok_or(Error::Poisoned)?, Box::new(preview))
            }
            Attempt::Answered(outcome) => KeyedPreview::Answered(outcome.answered(answer)?),
        })
    }

    /// The durable watermark below which keyed receipts may be retired.
    pub fn idempotency_retention_watermark(&self) -> Result<Option<Timestamp>, Error> {
        self.root()?.watermark()
    }

    /// Retires every keyed receipt issued before `before`, the effect ids
    /// it records with it, and raises the retention watermark to it; the
    /// watermark never falls. Answers how many receipts were retired.
    pub fn retire_keyed_runs(&self, before: Timestamp) -> Result<usize, Error> {
        let pass = admit::<RetireKeyedRunsOp>(&self.shared.admission)?;
        let mut retired = 0;
        self.moved(&pass, &[], |root, _| {
            let (delta, count) = root.retire_receipts(before)?;
            retired = count;
            Ok(delta)
        })?;
        Ok(retired)
    }
}
