//! The durable webhook inbox: one home record per delivery, keyed by its
//! provider and event, and one cursor per external subject, holding the
//! highest sequence admitted for it. Both are home records, which no undo,
//! checkout or fork rewinds: an undo on `MAIN` after a delivery landed
//! takes back its rows, never its inbox entry, so a sender's retry is
//! answered from the entry and the delivery never lands twice.
use worth_query_decl::{BoundedString, InlineBytes, WorthAction, WorthRecord};
use worth_query_host::{BranchId, Derivation, Timestamp, Value};

use crate::wire::{EventId, ProviderId, MAX_WEBHOOK_BODY};
use crate::Error;

const ACCEPTED: u64 = 0;
const SUPERSEDED: u64 = 1;
const ADMITTED: u64 = 2;
const REJECTED: u64 = 3;
const QUARANTINED: u64 = 4;

/// One delivery, as the inbox keeps it. List it among the program's
/// records.
#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(record = "worth.jobs.webhook_inbox", key(inbox), access = "owned")]
pub struct WebhookInbox {
    inbox: InlineBytes<32>,
    provider: BoundedString<64>,
    /// When the ingress appended it, on the home clock.
    received_at: Timestamp,
    /// The exact body, verified and bounded, not yet decoded.
    body: InlineBytes<MAX_WEBHOOK_BODY>,
    state: u64,
    /// For a superseded delivery, the sequence its subject had reached.
    seen_seq: u64,
    reason: u64,
    /// When it was admitted, on the home clock.
    admitted_at: Option<Timestamp>,
    /// The intake branch a staged admission landed it on.
    intake: Option<u64>,
    /// Outbound effect id correlated with an admitted reply, persisted so
    /// crash recovery never re-decodes the raw body under a changed budget.
    reply_effect: Option<u64>,
    /// Outbound webhook event id paired with `reply_effect`.
    reply_event: Option<InlineBytes<32>>,
}

/// The outbound webhook a reply answers: the effect's ledger id and the
/// event id its delivery carried, which the ledger's idempotency key for
/// that effect must reproduce. The reply is recorded in its event's own
/// admission commit, quarantined on an intake or not, and the effect is
/// confirmed right after it, or by recovery from the inbox entry.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Correlation {
    pub effect: u64,
    pub event: [u8; 32],
}

/// The highest sequence admitted for one external subject of one
/// provider. List it among the program's records.
#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(record = "worth.jobs.external_cursor", key(cursor), access = "owned")]
pub struct ExternalCursor {
    cursor: InlineBytes<32>,
    last_seq: u64,
}

/// A reply that answered one outbound webhook, keyed by that webhook's
/// event id, written by the reply's own admission commit: the outbound
/// effect's status question finds it and confirms the effect. List it
/// among the program's records, and among the writes of every provider's
/// admit action.
#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(record = "worth.jobs.webhook_reply", key(event), access = "owned")]
pub struct WebhookReply {
    event: InlineBytes<32>,
    inbox: InlineBytes<32>,
}

/// Appends deliveries and records refusals, as the ingress principal, and
/// settles a staged provider's entries on `MAIN`. List it among the
/// program's actions; only this crate runs it, and it writes nothing but
/// the inbox, its cursors and replies.
#[derive(WorthAction)]
#[worth(
    action = "worth.jobs.webhook_append",
    writes(WebhookInbox, ExternalCursor, WebhookReply),
    effect = external
)]
pub struct AppendWebhook {}

/// Where one delivery stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InboxStatus {
    /// Appended to the inbox; its admission is owed.
    Accepted,
    /// A repeat of a delivery the inbox already holds; nothing was
    /// appended. Only the ingress answers this; the entry keeps its own.
    Deduplicated,
    /// Its subject had already reached `seen_seq`; domain state was left
    /// alone.
    Superseded { seen_seq: u64 },
    /// Its admission committed at `at` on the home clock.
    Admitted { at: Timestamp },
    /// Admitted onto intake branch `branch_id` (staging admission), where
    /// it waits to be merged into `MAIN` or rejected; `MAIN` holds none of
    /// it yet.
    Quarantined { branch_id: BranchId },
    /// Its admission was refused and nothing landed.
    Rejected { reason: RejectReason },
}

/// Why an admission was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RejectReason {
    /// The body does not decode as the provider's event within budget.
    Malformed,
    /// The integration principal's authority did not stand at admission.
    Authority,
    /// A reply names no outbound effect this home sent under that event
    /// id, or one it never sent.
    UnknownCorrelation,
}

impl RejectReason {
    const ALL: [Self; 3] = [Self::Malformed, Self::Authority, Self::UnknownCorrelation];

    fn code(self) -> u64 {
        match self {
            Self::Malformed => 1,
            Self::Authority => 2,
            Self::UnknownCorrelation => 3,
        }
    }
}

/// The key of one delivery in the inbox: a digest of its provider and
/// event id, or of its provider and body for a provider deduplicating by
/// content.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InboxKey([u8; 32]);

impl InboxKey {
    /// The key of `provider`'s event `event`.
    pub fn of_event(provider: ProviderId, event: &EventId) -> Self {
        Self(
            Derivation::application("worth.jobs.webhook.inbox.v1")
                .framed(provider.as_str().as_bytes())
                .u64(0)
                .framed(event.as_str().as_bytes())
                .finish(),
        )
    }

    /// The key of `provider`'s delivery of `body`, for content dedupe.
    pub fn of_content(provider: ProviderId, body: &[u8]) -> Self {
        Self(
            Derivation::application("worth.jobs.webhook.inbox.v1")
                .framed(provider.as_str().as_bytes())
                .u64(1)
                .framed(body)
                .finish(),
        )
    }

    pub fn to_bytes(self) -> [u8; 32] {
        self.0
    }

    pub(crate) fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub(crate) fn key(self) -> Result<[Value; 1], Error> {
        Ok([Value::Bytes(worth_value::InlineBytes::try_new(
            self.0.to_vec(),
        )?)])
    }
}

/// The key of `provider`'s cursor for external subject `subject`.
pub(crate) fn cursor_key(
    provider: ProviderId,
    subject: &[u8],
) -> Result<([u8; 32], [Value; 1]), Error> {
    let digest = Derivation::application("worth.jobs.webhook.cursor.v1")
        .framed(provider.as_str().as_bytes())
        .framed(subject)
        .finish();
    let key = [Value::Bytes(worth_value::InlineBytes::try_new(
        digest.to_vec(),
    )?)];
    Ok((digest, key))
}

impl WebhookInbox {
    pub(crate) fn accepted(
        key: InboxKey,
        provider: ProviderId,
        now: Timestamp,
        body: &[u8],
    ) -> Result<Self, Error> {
        Ok(Self {
            inbox: InlineBytes::new(key.to_bytes())?,
            provider: BoundedString::new(provider.as_str())?,
            received_at: now,
            body: InlineBytes::new(body.to_vec())?,
            state: ACCEPTED,
            seen_seq: 0,
            reason: 0,
            admitted_at: None,
            intake: None,
            reply_effect: None,
            reply_event: None,
        })
    }

    pub(crate) fn body(&self) -> &[u8] {
        self.body.as_bytes()
    }

    pub(crate) fn is_accepted(&self) -> bool {
        self.state == ACCEPTED
    }

    pub(crate) fn supersede(&mut self, seen_seq: u64) {
        self.state = SUPERSEDED;
        self.seen_seq = seen_seq;
    }

    /// Settles the delivery admitted at `at`, on `MAIN` or on intake
    /// branch `intake`, persisting any correlated outbound reply target.
    pub(crate) fn admit(
        &mut self,
        at: Timestamp,
        intake: Option<BranchId>,
        reply: Option<Correlation>,
    ) -> Result<(), Error> {
        self.state = match intake {
            Some(_) => QUARANTINED,
            None => ADMITTED,
        };
        self.admitted_at = Some(at);
        self.intake = intake.map(BranchId::get);
        match reply {
            Some(correlation) => {
                self.reply_effect = Some(correlation.effect);
                self.reply_event = Some(InlineBytes::new(correlation.event)?);
            }
            None => {
                self.reply_effect = None;
                self.reply_event = None;
            }
        }
        Ok(())
    }

    /// Persisted outbound reply correlation recorded at admission, if any.
    pub(crate) fn reply_correlation(&self) -> Result<Option<Correlation>, Error> {
        match (self.reply_effect, &self.reply_event) {
            (None, None) => Ok(None),
            (Some(effect), Some(event)) => {
                let bytes: [u8; 32] = event
                    .as_bytes()
                    .try_into()
                    .map_err(|_| Error::UnknownWebhook)?;
                Ok(Some(Correlation {
                    effect,
                    event: bytes,
                }))
            }
            (Some(_), None) | (None, Some(_)) => Err(Error::UnknownWebhook),
        }
    }

    /// The intake branch a staged admission landed the delivery on.
    pub(crate) fn intake(&self) -> Option<BranchId> {
        match self.state {
            QUARANTINED => self.intake.map(BranchId::new),
            _ => None,
        }
    }

    pub(crate) fn reject(&mut self, reason: RejectReason) {
        self.state = REJECTED;
        self.reason = reason.code();
    }

    pub(crate) fn status(&self) -> Result<InboxStatus, Error> {
        Ok(match self.state {
            ACCEPTED => InboxStatus::Accepted,
            SUPERSEDED => InboxStatus::Superseded {
                seen_seq: self.seen_seq,
            },
            ADMITTED => InboxStatus::Admitted {
                at: self.admitted_at.ok_or(Error::UnknownWebhook)?,
            },
            QUARANTINED => InboxStatus::Quarantined {
                branch_id: self.intake().ok_or(Error::UnknownWebhook)?,
            },
            REJECTED => InboxStatus::Rejected {
                reason: RejectReason::ALL
                    .into_iter()
                    .find(|reason| reason.code() == self.reason)
                    .ok_or(Error::UnknownWebhook)?,
            },
            _ => return Err(Error::UnknownWebhook),
        })
    }
}

impl WebhookReply {
    pub(crate) fn of(event: [u8; 32], inbox: InboxKey) -> Result<Self, Error> {
        Ok(Self {
            event: InlineBytes::new(event)?,
            inbox: InlineBytes::new(inbox.to_bytes())?,
        })
    }

    pub(crate) fn key(event: [u8; 32]) -> Result<[Value; 1], Error> {
        Ok([Value::Bytes(worth_value::InlineBytes::try_new(
            event.to_vec(),
        )?)])
    }
}

impl ExternalCursor {
    pub(crate) fn at(cursor: [u8; 32], last_seq: u64) -> Result<Self, Error> {
        Ok(Self {
            cursor: InlineBytes::new(cursor)?,
            last_seq,
        })
    }

    pub(crate) fn last_seq(&self) -> u64 {
        self.last_seq
    }
}
