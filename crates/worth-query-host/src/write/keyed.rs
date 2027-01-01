//! Keyed, exactly-once runs: a client retrying one request under one
//! idempotency key commits it at most once, and learns honestly what its
//! call met. A windowed key carries when its caller first issued it, so a
//! retry after its receipt was retired is answered as unknown rather than
//! run twice. Unbounded keys never retire. A replay decodes the original
//! identities after admission. Effect status is read separately.

use std::sync::Arc;

use worth_home::{KeyedOutcome, KeyedRun, Landed, Receipt, RunBasis};
use worth_id::{BranchId, Stamp};
use worth_relational::{Reader, Tx};
use worth_value::Timestamp;

use super::act::{withheld, Write};
use super::action::ActionRun;
use super::preview::Staging;
use crate::home::Core;
use crate::Error;
use worth_query_runtime::IdempotencyUnknownReason;

/// What a keyed retry's original run recorded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplayReceipt {
    stamp: Stamp,
    issued_at: Timestamp,
    effects: Vec<u64>,
}

impl ReplayReceipt {
    /// The original publication's WAL stamp.
    pub fn stamp(&self) -> Stamp {
        self.stamp
    }

    /// The first issue instant, or `i64::MAX` microseconds for an unbounded key.
    pub fn issued_at(&self) -> Timestamp {
        self.issued_at
    }

    /// IDs only. Current effect state is an operator read.
    pub fn effects(&self) -> &[u64] {
        &self.effects
    }
}

/// The outcome observed by [`Session::observe_delivery`](crate::Session::observe_delivery).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Delivery {
    Published(Receipt),
    Replayed(ReplayReceipt),
}

/// An idempotency key: windowed by the instant its caller first issued
/// the request, or unbounded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdempotencyKey {
    pub(super) raw: [u8; 32],
    issued: Option<Timestamp>,
}

impl IdempotencyKey {
    /// A key its caller first issued at `issued_at`: its receipt retires
    /// once `OpsHome::retire_keyed_runs` passes that instant, and a
    /// retry after that returns error code `HOST_IDEMPOTENCY_UNKNOWN`.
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

    pub(crate) fn raw(&self) -> [u8; 32] {
        self.raw
    }

    /// The issue instant the spine keeps: an unbounded key's lies past
    /// every retention watermark.
    pub(super) fn issued(&self) -> Timestamp {
        self.issued.unwrap_or(KeyedRun::NEVER_RETIRED)
    }
}

/// A keyed run's refusal inside the spine's run: the front door's own,
/// the home's, or the one the caller's writes raised, kept as raised.
enum AttemptError<E> {
    Host(Error),
    Home(worth_relational::Error),
    Caller(E),
}

impl<E> From<Error> for AttemptError<E> {
    fn from(error: Error) -> Self {
        Self::Host(error)
    }
}

impl<E> From<worth_relational::Error> for AttemptError<E> {
    fn from(error: worth_relational::Error) -> Self {
        Self::Home(error)
    }
}

impl<E: From<Error>> AttemptError<E> {
    fn raised(self) -> E {
        match self {
            Self::Host(error) => error.into(),
            Self::Home(error) => Error::from(error).into(),
            Self::Caller(error) => error,
        }
    }
}

pub(super) type Preparation<'a, E> =
    Box<dyn FnOnce(worth_relational::BranchHead, worth_relational::ReadView) -> Result<(), E> + 'a>;

/// Only installed, replayable results have a stored representation.
/// Ephemeral outputs and batch results never need a codec.
pub(super) struct Replay<R> {
    repeat: super::Repeat,
    encode: fn(&R) -> Result<Vec<u8>, Error>,
    decode: fn(&[u8]) -> Result<R, Error>,
}
impl<R: worth_query_decl::Made> Replay<R> {
    pub(super) fn new(repeat: super::Repeat) -> Self {
        Self {
            repeat,
            encode: |made| Ok(worth_value::encode_column(made)?.into_vec()),
            decode: |bytes| {
                Ok(worth_value::decode_admitted(
                    bytes,
                    worth_value::DecodeBudget::STORED,
                )?)
            },
        }
    }
}

/// Run one admitted action. Home owns receipt lookup, preparation, head
/// fencing, retries and settlement. Release through the final attempt.
pub(super) fn run<
    P: worth_query_decl::lowering::ProgramScope,
    A,
    R,
    T: From<(R, Option<Delivery>)>,
    E: From<Error>,
>(
    core: &Arc<Core>,
    resources: &P::Resources,
    (branch, actor): (BranchId, Reader),
    review: RunBasis<crate::ReviewedHead>,
    replay: Option<Replay<R>>,
    action: &ActionRun,
    write: Write<'_, P, A, R, E>,
    prepare: Option<Preparation<'_, E>>,
    mut staging: Option<&mut Staging<'_, R, T, E>>,
) -> Result<T, E> {
    core.require_open()?;
    if review.head().is_some_and(|head| head.reader() != actor) {
        return Err(Error::from(worth_relational::Error::ForeignView).into());
    }
    let request = replay.as_ref().map(|codec| {
        let super::Repeat { key, request, .. } = codec.repeat;
        (key.raw, request, key.issued())
    });
    let mut run = KeyedRun::action(branch, actor, request, review.map(|h| *h.position()))
        .requiring(action.required());
    if staging.is_some() {
        run = run.staged();
    }
    let mut basis = None;
    let mut attempts = 0_u8;
    // The final attempt's view, when one ran, is what its answer rests on.
    let attempt = || -> Result<T, AttemptError<E>> {
        let prepare = prepare.map(|work| -> Preparation<'_, AttemptError<E>> {
            Box::new(move |head, view| work(head, view).map_err(AttemptError::Caller))
        });
        let outcome = core.rel.run_with_key(run, prepare, |tx: &mut Tx, made| {
            attempts = attempts.saturating_add(1);
            let view = basis.insert(tx.view()?);
            let drafted = ActionRun::draft(
                super::DraftAuthority::Admitted(action),
                core,
                (tx, &*view),
                resources,
                &mut *write,
            );
            let answer = drafted.map_err(AttemptError::Caller)?;
            if let Some(codec) = &replay {
                *made = (codec.encode)(&answer)?;
            }
            Ok::<_, AttemptError<E>>(answer)
        });
        let acted = match outcome? {
            KeyedOutcome::Executed(answer, landed) => match landed {
                Landed::Published(receipt) => (
                    answer,
                    Some(Delivery::Published(receipt.with_attempts(attempts))),
                ),
                Landed::Staged(preview) => {
                    let (Some(staging), Some(view)) = (staging.as_mut(), basis.as_ref()) else {
                        return Err(Error::release_unavailable().into());
                    };
                    let settled = (staging.settle)(action, answer, *preview, view);
                    return settled.map_err(AttemptError::Caller);
                }
            },
            KeyedOutcome::Replayed {
                made,
                stamp,
                issued: issued_at,
                effects,
                ..
            } => (
                (replay
                    .as_ref()
                    .ok_or_else(Error::release_unavailable)?
                    .decode)(made.as_bytes())?,
                Some(Delivery::Replayed(ReplayReceipt {
                    stamp,
                    issued_at,
                    effects: effects.ids(),
                })),
            ),
            KeyedOutcome::InFlight => return Err(Error::from(super::Refused::InFlight).into()),
            KeyedOutcome::Conflict => {
                return Err(Error::from(super::Refused::IdempotencyConflict {}).into())
            }
            KeyedOutcome::Indeterminate(_) => {
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::Indeterminate,
                )
                .into())
            }
            KeyedOutcome::IdempotencyUnknown => {
                let reason = IdempotencyUnknownReason::RetentionExpired;
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::IdempotencyUnknown { reason },
                )
                .into());
            }
        };
        Ok(acted.into())
    };
    // Opening an ordinary transaction can fail before it supplies a view.
    // There is no caller output to release in that case.
    let answer = match attempt() {
        Err(AttemptError::Host(error)) if error.is_indeterminate() => return Err(error.into()),
        Err(AttemptError::Home(error))
            if error.is_fatal() || (basis.is_none() && !action.has_view()) =>
        {
            return Err(Error::from(error).into())
        }
        answer => answer.map_err(AttemptError::raised),
    };
    let released = action.release_after(core, basis.as_ref(), || Ok(answer));
    if let Some(staging) = staging {
        staging.views.extend(basis);
    }
    withheld(released)
}
