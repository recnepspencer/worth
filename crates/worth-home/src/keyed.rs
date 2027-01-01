//! A receipt survives undo. Its address scopes the key to a branch and, for
//! reviewed writes, the reader. It binds the principal, request
//! and effects. Retired keys answer unknown. A preview holds the key until publication
//! or cancellation. Signed merges use the same claim and an unbounded receipt.

use crate::{publish::group::KeyHold, CommitOutcome, CommitPreview, Home, Receipt};
use std::{
    collections::btree_map::{BTreeMap, Entry},
    sync::{Arc, Mutex, Weak},
};
use worth_id::{BranchId, Derivation, Domain, EntityId, SchemaAspectId, Stamp};
use worth_relational::{
    admit, expectation_digest, key_entities, ActAsPrincipalOp, CommitOp, Error, Expectation,
    GatePass, KeyDecision, KeyedRunOp, Reader, ReplayEffects, RetireKeyedRunsOp, RowKey,
    SystemCluster, Tx, DEFAULT_RACE_RETRY_LIMIT, PRESENCE,
};
use worth_value::{Timestamp, Value};

/// Caller work on a detached snapshot, only after deciding the key.
type Preparation<'a, E> =
    Box<dyn FnOnce(worth_relational::BranchHead, worth_relational::ReadView) -> Result<(), E> + 'a>;

/// A direct review binds the position into the request and scopes the key
/// to its reader. A query review only fences a miss: its key is already scoped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RunBasis<H> {
    Latest,
    Reviewed(H),
    Query(H),
}
impl<H> RunBasis<H> {
    pub fn head(&self) -> Option<&H> {
        match self {
            Self::Latest => None,
            Self::Reviewed(head) | Self::Query(head) => Some(head),
        }
    }
    pub fn map<T>(self, f: impl FnOnce(H) -> T) -> RunBasis<T> {
        match self {
            Self::Latest => RunBasis::Latest,
            Self::Reviewed(head) => RunBasis::Reviewed(f(head)),
            Self::Query(head) => RunBasis::Query(f(head)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Request {
    key: [u8; 32],
    digest: [u8; 32],
    issued: Timestamp,
}

/// One principal's action, optionally bound to a durable request.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyedRun {
    branch: BranchId,
    reader: Reader,
    request: Option<Request>,
    basis: RunBasis<worth_relational::BranchHead>,
    expectations: Vec<Expectation>,
    required: Option<(worth_authz::Ability, EntityId)>,
    staged: bool,
}
impl KeyedRun {
    /// The issue instant of a key that is never retired: it lies past every retention watermark.
    pub const NEVER_RETIRED: Timestamp = worth_relational::NEVER_RETIRED;

    pub fn new(
        branch: BranchId,
        reader: Reader,
        key: [u8; 32],
        request: [u8; 32],
        issued: Timestamp,
    ) -> Self {
        Self::action(
            branch,
            reader,
            Some((key, request, issued)),
            RunBasis::Latest,
        )
    }

    pub fn action(
        branch: BranchId,
        reader: Reader,
        request: Option<([u8; 32], [u8; 32], Timestamp)>,
        basis: RunBasis<worth_relational::BranchHead>,
    ) -> Self {
        Self {
            branch,
            reader,
            request: request.map(|(key, digest, issued)| Request {
                key,
                digest,
                issued,
            }),
            basis,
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
    /// Settles the run's commit in memory instead of publishing it, once, on the head it begins
    /// on. No part of what the key is bound to: a retry replays however either run lands.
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
    /// Commits only if `aspect` of `entity` holds exactly the cell `expected`, as
    /// [`Tx::expect_cell`] states it; part of what the key is bound to.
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
    /// An earlier run of the same principal and request committed; its receipt row carries
    /// `stamp` and the ledger ids of the effects that run's commit sent.
    Replayed {
        stamp: Stamp,
        issued: Timestamp,
        made: worth_value::RawBytes,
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
            KeyDecision::Conflict | KeyDecision::Foreign | KeyDecision::Signed(..) => {
                Some(Self::Conflict)
            }
            KeyDecision::IdempotencyUnknown => Some(Self::IdempotencyUnknown),
            KeyDecision::Replayed {
                stamp,
                issued,
                made,
                effects,
            } => Some(Self::Replayed {
                stamp,
                issued,
                made,
                effects,
            }),
        }
    }
}

/// Keys in use now, each until its hold is dropped.
#[derive(Default)]
pub(crate) struct InFlight(Mutex<BTreeMap<RowKey, Weak<KeyHold>>>);
impl InFlight {
    /// `None` while another run holds `key`.
    pub(crate) fn claim(&self, key: RowKey) -> Result<Option<Arc<KeyHold>>, Error> {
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

/// In-flight claims and persisted receipts use exactly the same address.
/// Reviewed writes have a reader-scoped namespace so even a busy key
/// cannot be probed through another principal or a caller-chosen raw key.
fn run_key(branch: BranchId, key: [u8; 32], reviewed_by: Option<Reader>) -> RowKey {
    let mut address = Derivation::new(Domain::KeyedRun)
        .fixed(&branch.get().to_le_bytes())
        .fixed(&key);
    if let Some(reader) = reviewed_by {
        address = address.fixed(&reader.principal().to_le_bytes());
        if let Some(purpose) = reader.purpose() {
            address = address.fixed(&purpose.get().to_le_bytes());
        }
    }
    let digest = address.finish();
    let (entity, item) = key_entities(digest);
    RowKey::system(SystemCluster::KeyedRuns, entity, PRESENCE).with_item(item)
}

/// The digest a receipt binds: the principal, the caller's request digest
/// and every precondition the run states.
fn bound(run: &KeyedRun, request: Request) -> Result<[u8; 32], Error> {
    let digest = match run.basis {
        RunBasis::Reviewed(head) => head.bind_request(request.digest),
        RunBasis::Latest | RunBasis::Query(_) => request.digest,
    };
    binding(run.reader.principal(), digest, &run.expectations)
}
fn binding(
    principal: EntityId,
    request: [u8; 32],
    expectations: &[Expectation],
) -> Result<[u8; 32], Error> {
    Ok(Derivation::new(Domain::KeyedReceipt)
        .fixed(&principal.table().get().to_le_bytes())
        .fixed(&principal.slot().to_le_bytes())
        .fixed(&principal.generation().to_le_bytes())
        .fixed(&request)
        .fixed(&expectation_digest(expectations)?)
        .finish())
}
impl Home {
    /// Check an ordinary action retry without claiming the key or disclosing
    /// the receipt. Another principal or request cannot skip case evaluation.
    pub fn answered_action(
        &self,
        branch: BranchId,
        reader: Reader,
        key: [u8; 32],
        request: [u8; 32],
        issued: Timestamp,
        required: Option<(worth_authz::Ability, EntityId)>,
    ) -> Result<bool, Error> {
        let pass = admit::<KeyedRunOp>(&self.shared.admission)?;
        let mut tx = self.begin_tx(&pass, branch, Some(reader))?;
        let principal = reader.principal();
        let decision = tx.decide_key(
            Some((
                run_key(branch, key, None),
                issued,
                binding(principal, request, &[])?,
            )),
            principal,
            required,
            None,
        )?;
        Ok(matches!(decision, KeyDecision::Replayed { .. }))
    }

    /// Run once under the bound principal and preconditions. Replay or conflict uses the
    /// receipt alone. Retry read conflicts and preserve the caller’s refusal type.
    /// When supplied, preparation runs once under the claim. Its head fences the
    /// fresh attempt without changing the request bound to the receipt.
    pub fn run_with_key<R, E: From<Error>>(
        &self,
        run: KeyedRun,
        prepare: Option<Preparation<'_, E>>,
        mut action: impl FnMut(&mut Tx, &mut Vec<u8>) -> Result<R, E>,
    ) -> Result<KeyedOutcome<R>, E> {
        // Admit before claiming. Ordinary writes keep their own lifecycle
        // operation, including through settlement and publication.
        if run.request.is_some() {
            let pass = admit::<KeyedRunOp>(&self.shared.admission)?;
            self.run_keyed(&pass, run, prepare, &mut action)
        } else {
            let pass = admit::<ActAsPrincipalOp>(&self.shared.admission)?;
            self.run_keyed(&pass, run, prepare, &mut action)
        }
    }
    fn run_keyed<Op: CommitOp, R, E: From<Error>>(
        &self,
        pass: &GatePass<Op>,
        run: KeyedRun,
        prepare: Option<Preparation<'_, E>>,
        action: &mut dyn FnMut(&mut Tx, &mut Vec<u8>) -> Result<R, E>,
    ) -> Result<KeyedOutcome<R>, E> {
        let principal = run.reader.principal();
        let (receipt, hold) = if let Some(request) = run.request {
            let scope = matches!(run.basis, RunBasis::Reviewed(_)).then_some(run.reader);
            let key = run_key(run.branch, request.key, scope);
            let Some(hold) = self.shared.keyed.claim(key)? else {
                return Ok(KeyedOutcome::InFlight);
            };
            (
                Some((key, request.issued, bound(&run, request)?)),
                Some(hold),
            )
        } else {
            (None, None)
        };
        let decide = |tx: &mut Tx, head| {
            tx.decide_key(receipt, principal, run.required, head)
                .map(KeyedOutcome::decided)
        };
        let mut fence = run.basis.head().copied();
        if let Some(prepare) = prepare {
            let mut tx = self.begin_tx(pass, run.branch, Some(run.reader))?;
            if let Some(answer) = decide(&mut tx, fence)? {
                return Ok(answer);
            }
            let head = tx.opening_ref().token(tx.opening_root().home);
            let view = tx.view()?;
            drop(tx);
            prepare(head, view)?;
            // decide_key checks receipts first, then pins this exact head on a miss.
            fence = Some(head);
        }
        for _ in 0..DEFAULT_RACE_RETRY_LIMIT {
            let mut tx = self.begin_tx(pass, run.branch, Some(run.reader))?;
            if let Some(answer) = decide(&mut tx, fence)? {
                return Ok(answer);
            }
            tx.add_expectations(&run.expectations);
            let mut made = Vec::new();
            let answer = action(&mut tx, &mut made)?;
            // The commit's application records the effects it sends.
            if let Some((key, issued, digest)) = receipt {
                tx.record_keyed_receipt(key, principal, issued, digest, made)?;
            }
            if run.staged {
                let preview = self.preview_action(pass, tx, hold)?;
                let staged = Landed::Staged(Box::new(preview));
                return Ok(KeyedOutcome::Executed(answer, staged));
            }
            let named = tx.names_head();
            match self.commit_checked(pass, tx, super::publish::group::FenceCheck::Ordinary) {
                CommitOutcome::Committed(receipt) => {
                    return Ok(KeyedOutcome::Executed(answer, Landed::Published(receipt)))
                }
                CommitOutcome::ProvenNoEffect(error) if !named && error.is_lost_race() => {}
                CommitOutcome::ProvenNoEffect(refused) => return Err(refused.into()),
                CommitOutcome::Indeterminate(error) => {
                    return Ok(KeyedOutcome::Indeterminate(error))
                }
            }
        }
        Err(Error::Contended.into())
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

pub struct SignedClaim(BranchId, EntityId, [u8; 32], [u8; 32], Arc<KeyHold>);

pub enum SignedLookup<T> {
    Available(T),
    Busy,
    Conflict,
    Published(worth_authz::SignedAction, worth_id::CommitId, Stamp),
}

fn request(
    home: worth_id::HomeId,
    target: BranchId,
    digest: worth_merge::ApprovalDigest,
) -> [u8; 32] {
    Derivation::new(Domain::KeyedReceipt)
        .framed(b"signed-merge-receipt/v1")
        .fixed(&home.to_bytes())
        .u64(target.get())
        .fixed(digest.as_bytes())
        .finish()
}
impl SignedClaim {
    pub(crate) fn record(
        self,
        tx: &mut Tx,
        ticket: [u8; 32],
        digest: worth_merge::ApprovalDigest,
    ) -> Result<Arc<KeyHold>, Error> {
        let Self(branch, principal, raw, binding, hold) = self;
        if branch != tx.branch()
            || Some(principal) != tx.actor()
            || raw != ticket
            || binding
                != self::binding(
                    principal,
                    request(tx.opening_root().home, branch, digest),
                    &[],
                )?
        {
            return Err(Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            ));
        }
        let key = run_key(branch, ticket, None);
        let issued = worth_relational::NEVER_RETIRED;
        if !matches!(
            tx.decide_key(Some((key, issued, binding)), principal, None, None)?,
            KeyDecision::Run
        ) {
            return Err(Error::ActionPlanSpent);
        }
        tx.record_keyed_receipt(key, principal, issued, binding, Vec::new())?;
        Ok(hold)
    }
}
impl Home {
    pub fn claim_signed(
        &self,
        branch: BranchId,
        principal: EntityId,
        key: [u8; 32],
        digest: worth_merge::ApprovalDigest,
    ) -> Result<SignedLookup<SignedClaim>, Error> {
        self.lookup_signed(branch, principal, key, digest, |bound| {
            Ok(self
                .shared
                .keyed
                .claim(run_key(branch, key, None))?
                .map(|hold| SignedClaim(branch, principal, key, bound, hold)))
        })
    }
    pub fn signed_status(
        &self,
        branch: BranchId,
        principal: EntityId,
        key: [u8; 32],
        digest: worth_merge::ApprovalDigest,
    ) -> Result<SignedLookup<()>, Error> {
        self.lookup_signed(branch, principal, key, digest, |_| {
            let busy = self
                .shared
                .keyed
                .0
                .lock()
                .map_err(|_| Error::Poisoned)?
                .get(&run_key(branch, key, None))
                .is_some_and(|v| v.strong_count() > 0);
            Ok((!busy).then_some(()))
        })
    }
    fn lookup_signed<T>(
        &self,
        branch: BranchId,
        principal: EntityId,
        key: [u8; 32],
        digest: worth_merge::ApprovalDigest,
        reserve: impl FnOnce([u8; 32]) -> Result<Option<T>, Error>,
    ) -> Result<SignedLookup<T>, Error> {
        let pass = admit::<KeyedRunOp>(&self.shared.admission)?;
        self.check_health()?;
        let bound = binding(principal, request(self.home_id(), branch, digest), &[])?;
        let available = reserve(bound)?;
        let mut tx = self.begin_tx(&pass, branch, Some(principal.into()))?;
        Ok(
            match tx.decide_key(
                Some((
                    run_key(branch, key, None),
                    worth_relational::NEVER_RETIRED,
                    bound,
                )),
                principal,
                None,
                None,
            )? {
                KeyDecision::Signed(a, id, stamp) if a.digest == digest.to_bytes() => {
                    SignedLookup::Published(a, id, stamp)
                }
                KeyDecision::Run => match available {
                    Some(value) => SignedLookup::Available(value),
                    None => SignedLookup::Busy,
                },
                KeyDecision::Foreign => return Err(Error::ReleaseUnavailable),
                KeyDecision::IdempotencyUnknown => return Err(Error::Poisoned),
                KeyDecision::Signed(..) | KeyDecision::Conflict | KeyDecision::Replayed { .. } => {
                    SignedLookup::Conflict
                }
            },
        )
    }
}
