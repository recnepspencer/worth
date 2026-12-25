//! Keyed runs: an action run at most once per `(branch, key)`, bound to
//! the principal that ran it and to its request. The receipt is a home row
//! written in the action's own commit, so it is decided at the same fence
//! and no undo of the branch rewinds it; a retry answers from the receipt,
//! which also records the ledger ids of the effects the run's commit sent.
//! Receipts issued before the durable retention watermark may have been
//! retired, so a key that old with no receipt is answered as unknown.
//! A run may be staged instead of published ([`KeyedRun::staged`]): its
//! receipt is sealed into the settled preview, and its key stays in use
//! until that preview is published or dropped.

use std::collections::btree_map::{BTreeMap, Entry};
use std::sync::{Arc, Mutex, Weak};

use worth_id::{BranchId, Derivation, Domain, EntityId, SchemaAspectId, Stamp};
use worth_value::{Timestamp, Value};

use super::commit_preview::{CommitPreview, KeyHold};
use super::{CommitOutcome, Home, Receipt};
use worth_relational::KeyDecision;
use worth_relational::{admit, KeyedRunOp, RetireKeyedRunsOp};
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
    staged: bool,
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
            staged: false,
        }
    }

    /// A typed action checks its declared right on the receipt snapshot too.
    pub fn requiring(mut self, right: Option<(worth_authz::Ability, EntityId)>) -> Self {
        self.required = right;
        self
    }

    /// Settles the run's commit in memory instead of publishing it, once, on
    /// the head it begins on. No part of what the key is bound to: a retry
    /// replays however either run lands.
    pub fn staged(mut self) -> Self {
        self.staged = true;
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
    /// This call ran the action and settled the receipt with it.
    Executed(R, Landed),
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

/// Where an executed run's commit and receipt stand.
#[derive(Debug)]
pub enum Landed {
    Published(Receipt),
    /// Settled, for a [`KeyedRun::staged`] run: [`CommitPreview::publish`]
    /// lands both, and only then is the key used.
    Staged(Box<CommitPreview>),
}

impl<R> KeyedOutcome<R> {
    /// What the key alone answers; `None` when the action must run.
    fn decided(decision: KeyDecision) -> Option<Self> {
        match decision {
            KeyDecision::Run => None,
            KeyDecision::Conflict => Some(Self::Conflict),
            KeyDecision::IdempotencyUnknown => Some(Self::IdempotencyUnknown),
            KeyDecision::Replayed {
                stamp,
                issued,
                effects,
            } => Some(Self::Replayed {
                stamp,
                issued,
                effects,
            }),
        }
    }
}

/// Keys in use now, each until its hold is dropped.
#[derive(Default)]
pub(crate) struct InFlight(Mutex<BTreeMap<(BranchId, [u8; 32]), Weak<KeyHold>>>);

impl InFlight {
    /// `None` while another run holds `key`.
    fn claim(&self, key: (BranchId, [u8; 32])) -> Result<Option<Arc<KeyHold>>, Error> {
        let mut held = self.0.lock().map_err(|_| Error::Poisoned)?;
        held.retain(|_, hold| hold.strong_count() > 0);
        Ok(match held.entry(key) {
            Entry::Occupied(_) => None,
            Entry::Vacant(free) => {
                let hold = Arc::new(KeyHold);
                free.insert(Arc::downgrade(&hold));
                Some(hold)
            }
        })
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
        self.run_keyed(run, &mut action)
    }

    fn run_keyed<R, E: From<Error>>(
        &self,
        run: KeyedRun,
        action: &mut dyn FnMut(&mut Tx) -> Result<R, E>,
    ) -> Result<KeyedOutcome<R>, E> {
        // Admitted before the key is claimed: a closing home answers
        // `HomeClosed`, never `InFlight`, and claims nothing.
        let pass = admit::<KeyedRunOp>(&self.shared.admission)?;
        let Some(hold) = self.shared.keyed.claim((run.branch, run.key))? else {
            return Ok(KeyedOutcome::InFlight);
        };
        let key = run_key(run.branch, run.key);
        for _ in 0..ATTEMPTS {
            let mut tx = self.begin_tx(&pass, run.branch, Some(run.principal))?;
            let digest = bound(&run)?;
            let decision = tx.decide_key(key, run.principal, run.issued, digest, run.required)?;
            if let Some(answered) = KeyedOutcome::decided(decision) {
                return Ok(answered);
            }
            tx.add_expectations(&run.expectations);
            let answer = action(&mut tx)?;
            // The commit's application records the effects it sends.
            tx.record_keyed_receipt(key, run.principal, run.issued, digest)?;
            if run.staged {
                let preview = self.preview_admitted(&pass, tx, Some(hold))?;
                let staged = Landed::Staged(Box::new(preview));
                return Ok(KeyedOutcome::Executed(answer, staged));
            }
            let fenced = tx.head_fenced();
            match self.commit_checked(&pass, tx, super::publish::group::FenceCheck::Ordinary) {
                CommitOutcome::Committed(receipt) => {
                    return Ok(KeyedOutcome::Executed(answer, Landed::Published(receipt)))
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
