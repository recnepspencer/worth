//! Keyed, exactly-once runs: a client retrying one request under one
//! idempotency key commits it at most once, and learns honestly what its
//! call met. A windowed key carries when its caller first issued it, so a
//! retry after its receipt was retired is answered as unknown rather than
//! run twice; an unbounded key is never retired. A replay reports the live
//! state of every effect the first run sent, never a settled-looking
//! stand-in. An executed run carries its account like a fresh one.

use std::sync::Arc;

use worth_home::{KeyedOutcome, KeyedRun, Landed};
use worth_id::BranchId;
use worth_relational::{Reader, Tx};
use worth_value::Timestamp;

use super::act::withheld;
use super::action::ActionRun;
use super::preview::Staging;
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
enum Refused<E> {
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
    fn raised(self) -> E {
        match self {
            Self::Host(error) => error.into(),
            Self::Home(error) => Error::from(error).into(),
            Self::Caller(error) => error,
        }
    }
}

/// Runs `write` as admitted `action` under idempotency `key` for
/// `request`: the spine runs it again on a moved head itself, counting
/// here how many times it ran. With `staging` it runs once, and what it
/// settled is handed there instead of published.
pub(super) fn run<P, A, R, T: From<Acted<R>>, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    (key, request): (RunKey, [u8; 32]),
    action: &ActionRun,
    mut write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, E>,
    mut staging: Option<&mut Staging<'_, R, T, E>>,
) -> Result<T, E> {
    core.admit(FrontDoorOp::KeyedRun)?;
    let principal = actor.principal();
    let mut run = KeyedRun::new(branch, principal, key.raw, request, key.issued())
        .requiring(action.required());
    if staging.is_some() {
        run = run.staged();
    }
    let mut basis = None;
    let mut attempts = 0_u8;
    // The final attempt's view, when one ran, is what its answer rests on.
    let attempt = || -> Result<T, Refused<E>> {
        let outcome = core.rel.run_with_key(run, |tx: &mut Tx| {
            attempts = attempts.saturating_add(1);
            tx.set_gate_purpose(actor.purpose());
            let view = basis.insert(tx.view()?);
            let drafted = action.draft(core, (tx, &*view), &mut write);
            drafted.map_err(Refused::Caller)
        });
        let acted = match outcome? {
            KeyedOutcome::Executed(answer, landed) => match landed {
                Landed::Published(receipt) => {
                    let committed = super::act::landed(core, (branch, actor), receipt, attempts);
                    Acted::Executed(answer, committed)
                }
                Landed::Staged(preview) => {
                    let (Some(staging), Some(view)) = (staging.as_mut(), basis.as_ref()) else {
                        return Err(Error::ReleaseUnavailable.into());
                    };
                    let settled = (staging.settle)(action, answer, *preview, view);
                    return settled.map_err(Refused::Caller);
                }
            },
            KeyedOutcome::Replayed {
                stamp,
                issued,
                effects,
            } => replayed_effects(stamp, issued, effects)?,
            KeyedOutcome::InFlight => Acted::InFlight,
            KeyedOutcome::Conflict => Acted::Conflict,
            KeyedOutcome::Indeterminate(error) => Acted::indeterminate(error),
            KeyedOutcome::IdempotencyUnknown => {
                let reason = IdempotencyUnknownReason::RetentionExpired;
                return Err(Error::IdempotencyUnknown { reason }.into());
            }
        };
        Ok(acted.into())
    };
    // A failed home refuses every caller alike, whatever any of them may
    // see: told without a release, as an unkeyed run's is.
    let answer = match attempt() {
        Err(Refused::Home(error)) if error.is_fatal() => return Err(Error::from(error).into()),
        answer => answer.map_err(Refused::raised),
    };
    let released = action.release_after(core, basis.as_ref(), || Ok(answer));
    if let Some(staging) = staging {
        staging.views.extend(basis);
    }
    withheld(released)
}

fn replayed_effects<R>(
    stamp: worth_id::Stamp,
    issued: Timestamp,
    effects: worth_relational::ReplayEffects,
) -> Result<Acted<R>, Error> {
    Ok(Acted::Replayed {
        stamp,
        issued,
        effects: worth_relational::EffectRecord::replayed(effects)?,
    })
}
