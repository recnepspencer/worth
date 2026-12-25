//! Keyed, exactly-once runs: a client retrying one request under one
//! idempotency key commits it at most once, and learns honestly what its
//! call met. A windowed key carries when its caller first issued it, so a
//! retry after its receipt was retired is answered as unknown rather than
//! run twice; an unbounded key is never retired. A replay reports the live
//! state of every effect the first run sent, never a settled-looking
//! stand-in. An executed run carries its account like a fresh one.

use std::sync::Arc;

use worth_authz::IntentDigest;
use worth_home::{KeyedOutcome, KeyedRun};
use worth_id::{derive, BranchId, Domain};
use worth_relational::{Reader, Tx};
use worth_value::Timestamp;

use super::act::withheld;
use super::action::ActionRun;
use super::{Acted, Draft};
use crate::error::IdempotencyUnknownReason;
use crate::home::Core;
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
        self.issued.unwrap_or(KeyedRun::NEVER_RETIRED)
    }
}

/// A keyed run's refusal inside the spine's run: the front door's own,
/// the home's, or the one the caller's writes raised, kept as raised.
pub(super) enum Refused<E> {
    Host(Error),
    Home(worth_relational::Error),
    Caller(E),
}

impl<E> From<Error> for Refused<E> {
    fn from(error: Error) -> Self {
        Self::Host(error)
    }
}

impl<E> From<worth_relational::Error> for Refused<E> {
    fn from(error: worth_relational::Error) -> Self {
        Self::Home(error)
    }
}

impl<E: From<Error>> Refused<E> {
    pub(super) fn raised(self) -> E {
        match self {
            Self::Host(error) => error.into(),
            Self::Home(error) => Error::from(error).into(),
            Self::Caller(error) => error,
        }
    }
}

/// The request a key is bound to: the caller's digest of its inputs under
/// the action and subject it runs. Every door binds a key through here, so
/// a key one door committed answers a retry at another.
pub(super) fn bound(intent: IntentDigest, request: [u8; 32]) -> [u8; 32] {
    derive(Domain::KeyedReceipt, &[intent.as_bytes(), &request])
}

/// The spine's run of admitted `action` under `key` for bound `request`.
pub(super) fn keyed_run(
    core: &Core,
    (branch, actor): (BranchId, Reader),
    (key, request): (RunKey, [u8; 32]),
    action: &ActionRun,
) -> Result<KeyedRun, Error> {
    core.admit(FrontDoorOp::KeyedRun)?;
    let run = KeyedRun::new(branch, actor.principal(), key.raw, request, key.issued());
    Ok(run.requiring(action.required()))
}

/// What `outcome` tells the caller, a landed commit after `attempts` tries
/// announced.
pub(super) fn answered<R>(
    core: &Core,
    target: (BranchId, Reader),
    outcome: KeyedOutcome<R>,
    attempts: u8,
) -> Result<Acted<R>, Error> {
    Ok(match outcome {
        KeyedOutcome::Executed(answer, receipt) => {
            Acted::Executed(answer, super::act::landed(core, target, receipt, attempts))
        }
        KeyedOutcome::Replayed {
            stamp,
            issued,
            effects,
        } => Acted::Replayed {
            stamp,
            issued,
            effects: worth_relational::EffectRecord::replayed(effects)?,
        },
        KeyedOutcome::InFlight => Acted::InFlight,
        KeyedOutcome::Conflict => Acted::Conflict,
        KeyedOutcome::Indeterminate(error) => Acted::indeterminate(error),
        KeyedOutcome::IdempotencyUnknown => {
            let reason = IdempotencyUnknownReason::RetentionExpired;
            return Err(Error::IdempotencyUnknown { reason });
        }
    })
}

/// Runs `write` as admitted `action` under idempotency `key` for
/// `request`: the spine runs it again on a moved head itself, counting
/// here how many times it ran.
pub(super) fn run<P, A, R, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    (key, request): (RunKey, [u8; 32]),
    action: &ActionRun,
    mut write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, E>,
) -> Result<Acted<R>, E> {
    let principal = actor.principal();
    let run = keyed_run(core, (branch, actor), (key, request), action)?;
    let mut basis = None;
    let mut attempts = 0_u8;
    // The final attempt's view, when one ran, is what its answer rests on.
    let attempt = || -> Result<Acted<R>, Refused<E>> {
        let outcome = core.rel.run_with_key(run, |tx: &mut Tx| {
            attempts = attempts.saturating_add(1);
            tx.set_gate_purpose(actor.purpose());
            let view = basis.insert(tx.view()?);
            action.seal(core, tx)?;
            let written = super::write_in(core, (tx, &*view), Some(action.decl()), &mut write);
            let (answer, log) = written.map_err(Refused::Caller)?;
            action.fence(tx, principal)?;
            super::note(core, tx, principal, log.summary)?;
            Ok::<_, Refused<E>>(answer)
        });
        Ok(answered(core, (branch, actor), outcome?, attempts)?)
    };
    // A failed home refuses every caller alike, whatever any of them may
    // see: told without a release, as an unkeyed run's is.
    let answer = match attempt() {
        Err(Refused::Home(error)) if error.is_fatal() => return Err(Error::from(error).into()),
        answer => answer.map_err(Refused::raised),
    };
    let released = action.release_after(core, basis.as_ref(), || Ok(answer));
    withheld(released)
}
