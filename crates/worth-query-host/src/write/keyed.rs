//! Keyed, exactly-once runs: a client retrying one request under one
//! idempotency key commits it at most once, and learns honestly what its
//! call met. A windowed key carries when its caller first issued it, so a
//! retry after its receipt was retired is answered as unknown rather than
//! run twice; an unbounded key is never retired. A replay reports the live
//! state of every effect the first run sent, never a settled-looking
//! stand-in. An executed run is journaled like a batch.

use worth_id::{BranchId, EntityId, Stamp};
use worth_query_decl::ActionDecl;
use worth_relational::{EffectRecord, KeyedOutcome, KeyedRun, Receipt, Tx};
use worth_value::{Timestamp, Value};

use super::Write;
use crate::diagnostics::TransactionKind;
use crate::error::IdempotencyUnknownReason;
use crate::home::{corrupt, put_in, Core, HostRecord};
use crate::journal;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// An idempotency key: windowed by the instant its caller first issued
/// the request, or unbounded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunKey {
    raw: [u8; 32],
    issued: Option<Timestamp>,
}

impl RunKey {
    /// A key its caller first issued at `issued_at`: its receipt retires
    /// once `HomeStorage::retire_keyed_runs` passes that instant, and a
    /// retry after that is answered [`Error::IdempotencyUnknown`].
    pub const fn windowed(issued_at: Timestamp, raw: [u8; 32]) -> Self {
        Self {
            raw,
            issued: Some(issued_at),
        }
    }

    /// An opaque key with no issue time: its receipt is never retired.
    pub const fn unbounded(raw: [u8; 32]) -> Self {
        Self { raw, issued: None }
    }

    /// A UUIDv7 key, windowed by the millisecond timestamp it carries.
    pub fn uuid_v7(uuid: [u8; 16]) -> Self {
        let mut millis = [0; 8];
        millis[2..].copy_from_slice(&uuid[..6]);
        let micros =
            i64::try_from(u64::from_be_bytes(millis).saturating_mul(1000)).unwrap_or(i64::MAX);
        let mut raw = [0; 32];
        raw[..16].copy_from_slice(&uuid);
        Self::windowed(Timestamp::from_unix_micros(micros), raw)
    }

    pub fn raw(&self) -> [u8; 32] {
        self.raw
    }

    /// When the caller first issued the request; `None` when unbounded.
    pub fn issued_at(&self) -> Option<Timestamp> {
        self.issued
    }

    /// The issue instant the spine keeps: an unbounded key's lies past
    /// every retention watermark.
    fn issued(&self) -> Timestamp {
        self.issued.unwrap_or(Timestamp::from_unix_micros(i64::MAX))
    }
}

/// What became of a keyed run.
#[derive(Debug)]
pub enum KeyedRunOutcome<R> {
    /// This call ran the write and committed it with the receipt.
    Executed(R, Receipt),
    /// An earlier run of the same principal and request committed; its
    /// receipt row carries `stamp`. `effects` are the effects that run
    /// sent, each in its live ledger state; `None` when the host cannot
    /// tell which they were.
    Replayed {
        stamp: Stamp,
        issued: Timestamp,
        effects: Option<Vec<EffectRecord>>,
    },
    /// A run of the same key is executing now in this home.
    InFlight,
    /// The key was used by another principal or for another request.
    Conflict,
    /// The commit reached the WAL but its outcome is left to recovery.
    Indeterminate(Error),
}

/// One keyed request at the front door.
pub(crate) struct KeyedCall<'a> {
    pub(crate) target: (BranchId, EntityId),
    pub(crate) key: RunKey,
    pub(crate) request: [u8; 32],
    pub(crate) action: Option<&'a ActionDecl>,
}

/// Runs `write` under `call`'s key, with the program's invariants and,
/// for a declared action, its write confinement and effects.
pub(crate) fn run_with_key<P, R>(
    core: &Core,
    call: KeyedCall<'_>,
    mut write: impl FnMut(&mut Write<'_, P>) -> Result<R, Error>,
) -> Result<KeyedRunOutcome<R>, Error> {
    core.admit(FrontDoorOp::KeyedRun)?;
    let KeyedCall {
        target: (branch, principal),
        key,
        request,
        action,
    } = call;
    let actor = (TransactionKind::Batch, principal);
    let run = KeyedRun::new(branch, principal, key.raw, request, key.issued());
    let outcome = core.rel.run_with_key(run, |tx: &mut Tx| {
        let at = (branch, principal, tx.base_head());
        let mut sent = 0;
        let (answer, summary) = super::write_in(core, tx, at, |w: &mut Write<'_, P>| {
            w.admit_effects(action);
            let answer = write(w)?;
            if let Some(decl) = action {
                super::confine(decl, w)?;
            }
            sent = w.log.effects;
            Ok(answer)
        })?;
        if sent > 0 {
            put_in(
                tx,
                &KeyedEffects {
                    branch,
                    key: key.raw,
                    sent,
                    ids: Vec::new(),
                },
            )?;
        }
        journal::note(core, tx, actor, summary.as_deref())?;
        Ok::<_, Error>(answer)
    })?;
    Ok(match outcome {
        KeyedOutcome::Executed(answer, receipt) => {
            if !receipt.effects().is_empty() {
                let ids = receipt.effects().to_vec();
                let sent = u64::try_from(ids.len()).unwrap_or(u64::MAX);
                let index = KeyedEffects {
                    branch,
                    key: key.raw,
                    sent,
                    ids,
                };
                core.records().edit(|records| records.put(&index))?;
            }
            journal::announce(core, actor, branch, &receipt)?;
            KeyedRunOutcome::Executed(answer, receipt)
        }
        KeyedOutcome::Replayed { stamp, issued } => KeyedRunOutcome::Replayed {
            stamp,
            issued,
            effects: replayed_effects(core, branch, key.raw)?,
        },
        KeyedOutcome::InFlight => KeyedRunOutcome::InFlight,
        KeyedOutcome::Conflict => KeyedRunOutcome::Conflict,
        KeyedOutcome::Indeterminate(error) => KeyedRunOutcome::Indeterminate(error.into()),
        KeyedOutcome::IdempotencyUnknown => {
            return Err(Error::IdempotencyUnknown {
                reason: IdempotencyUnknownReason::RetentionExpired,
            })
        }
    })
}

/// The effects the run under `key` sent, each as the ledger holds it now;
/// `None` when the run sent some but their ids were never indexed.
fn replayed_effects(
    core: &Core,
    branch: BranchId,
    key: [u8; 32],
) -> Result<Option<Vec<EffectRecord>>, Error> {
    let Some(index) = core
        .records()
        .get::<KeyedEffects>(&index_key(branch, key))?
    else {
        return Ok(Some(Vec::new()));
    };
    if u64::try_from(index.ids.len()).ok() != Some(index.sent) {
        return Ok(None);
    }
    let live = index.ids.iter().map(|id| core.rel.effect(*id));
    Ok(Some(live.collect::<Result<_, _>>()?))
}

/// The effects one keyed run sent: how many, written in the run's own
/// commit, and their ledger ids, indexed once it committed.
struct KeyedEffects {
    branch: BranchId,
    key: [u8; 32],
    sent: u64,
    ids: Vec<u64>,
}

fn index_key(branch: BranchId, key: [u8; 32]) -> Vec<u8> {
    [&branch.get().to_le_bytes()[..], &key].concat()
}

impl HostRecord for KeyedEffects {
    const SPACE: &'static str = "worth.host.keyed-effects";
    const INDEXED: bool = false;

    fn key(&self) -> Vec<u8> {
        index_key(self.branch, self.key)
    }

    fn fields(&self) -> Vec<Value> {
        let ids = self.ids.iter().map(|id| Value::UInt(*id));
        std::iter::once(Value::UInt(self.sent)).chain(ids).collect()
    }

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let refuse = || corrupt("keyed effects record");
        let (branch, raw) = key.split_at_checked(8).ok_or_else(refuse)?;
        let [Value::UInt(sent), ids @ ..] = fields else {
            return Err(refuse());
        };
        let ids = (ids.iter())
            .map(|id| {
                let Value::UInt(id) = id else {
                    return Err(refuse());
                };
                Ok(*id)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            branch: BranchId::new(u64::from_le_bytes(branch.try_into().map_err(|_| refuse())?)),
            key: raw.try_into().map_err(|_| refuse())?,
            sent: *sent,
            ids,
        })
    }
}
