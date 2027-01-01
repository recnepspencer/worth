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

use super::act::{withheld, Write};
use super::action::ActionRun;
use super::preview::Staging;
use super::Acted;
use crate::home::Core;
use crate::Error;
use worth_query_runtime::IdempotencyUnknownReason;

/// An idempotency key: windowed by the instant its caller first issued
/// the request, or unbounded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunKey {
    raw: [u8; 32],
    issued: Option<Timestamp>,
    request: Option<[u8; 32]>,
}

impl RunKey {
    /// A key its caller first issued at `issued_at`: its receipt retires
    /// once `OpsHome::retire_keyed_runs` passes that instant, and a
    /// retry after that is answered `ErrorKind::IdempotencyUnknown`.
    pub const fn windowed(issued_at: Timestamp, raw: [u8; 32]) -> Self {
        Self {
            raw,
            issued: Some(issued_at),
            request: None,
        }
    }

    /// An opaque key with no issue time: its receipt is never retired.
    pub const fn unbounded(raw: [u8; 32]) -> Self {
        Self {
            raw,
            issued: None,
            request: None,
        }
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

    /// Bind an extra caller-chosen request digest alongside the action's
    /// canonical typed input (which every keyed run already binds).
    #[must_use]
    pub const fn with_request(mut self, digest: [u8; 32]) -> Self {
        self.request = Some(digest);
        self
    }

    pub(crate) fn reviewed<A: worth_query_decl::lowering::WorthAction>(
        mut self,
        query_reader: Option<Reader>,
    ) -> super::Repeat {
        // Revision receipts are already reader-scoped by Home. A query
        // review carries its position only into the draft, so scope its key
        // here before admission, including for an in-flight request.
        if let Some(reader) = query_reader {
            let purpose = reader.purpose().map(|p| p.get().to_le_bytes());
            self.raw = worth_id::derive(
                worth_id::Domain::QueryReviewKey,
                &[
                    &self.raw,
                    &reader.principal().to_le_bytes(),
                    purpose.as_slice().as_flattened(),
                ],
            );
        }
        let payload = self.request.as_ref().map_or(&[][..], |b| b.as_slice());
        let request = worth_id::derive(
            worth_id::Domain::KeyedReceipt,
            &[
                &A::ACTION.version().to_le_bytes(),
                &self.issued().unix_micros().to_le_bytes(),
                payload,
            ],
        );
        self.with_request(request).bind()
    }

    pub(super) fn bind(self) -> super::Repeat {
        super::Repeat::Keyed {
            key: self,
            request: self.request.unwrap_or_default(),
        }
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
/// `request`. Only latest actions can retry on movement. Staged writes
/// hand the settlement to the caller for separate publication.
pub(super) fn run<
    P: worth_query_decl::lowering::ProgramScope,
    A,
    R,
    T: From<Acted<R>>,
    E: From<Error>,
>(
    core: &Arc<Core>,
    resources: &P::Resources,
    (branch, actor): (BranchId, Reader),
    (key, request, reviewed): (RunKey, [u8; 32], Option<&crate::ReviewedHead>),
    action: &ActionRun,
    write: Write<'_, P, A, R, E>,
    mut staging: Option<&mut Staging<'_, R, T, E>>,
) -> Result<T, E> {
    core.require_open()?;
    let mut run =
        KeyedRun::new(branch, actor, key.raw, request, key.issued()).requiring(action.required());
    if let Some(review) = reviewed {
        if review.reader() != actor {
            return Err(Error::from(worth_relational::Error::ForeignView).into());
        }
        run = run.reviewed(*review.position());
    }
    if staging.is_some() {
        run = run.staged();
    }
    let mut basis = None;
    let mut attempts = 0_u8;
    // The final attempt's view, when one ran, is what its answer rests on.
    let attempt = || -> Result<T, Refused<E>> {
        let outcome = core.rel.run_with_key(run, |tx: &mut Tx| {
            attempts = attempts.saturating_add(1);
            let view = basis.insert(tx.view()?);
            let drafted = action.draft(core, (tx, &*view), resources, &mut *write);
            drafted.map_err(Refused::Caller)
        });
        let acted = match outcome? {
            KeyedOutcome::Executed(answer, landed) => match landed {
                Landed::Published(receipt) => {
                    let committed = super::act::landed(branch, receipt, attempts);
                    Acted::Executed(answer, committed)
                }
                Landed::Staged(preview) => {
                    let (Some(staging), Some(view)) = (staging.as_mut(), basis.as_ref()) else {
                        return Err(Error::release_unavailable().into());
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
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::IdempotencyUnknown { reason },
                )
                .into());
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
