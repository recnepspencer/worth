//! The durable webhook inbox: one home record per delivery, keyed by its
//! provider and event, and one cursor per external subject, holding the
//! highest sequence admitted for it. Both are home records, which no undo,
//! checkout or fork rewinds: an undo on `MAIN` after a delivery landed
//! takes back its rows, never its inbox entry, so a sender's retry is
//! answered from the entry and the delivery never lands twice.
use worth_query_decl::lowering::Derivation;
use worth_query_decl::{
    BoundedString, EntityId, InlineBytes, PurposeId, Timestamp, WorthAction, WorthBinaryValue,
    WorthRecord,
};
use worth_query_host::BranchId;

use crate::wire::{EventId, ProviderId, MAX_WEBHOOK_BODY};
use crate::Error;

const ACCEPTED: u64 = 0;
const SUPERSEDED: u64 = 1;
const ADMITTED: u64 = 2;
const REJECTED: u64 = 3;
const QUARANTINED: u64 = 4;
/// A stored [`Correlation`]: its effect's id, then its event id.
const REPLY_BYTES: usize = 40;

pub(crate) const OP_APPEND: u8 = 0;
pub(crate) const OP_REJECT: u8 = 1;
pub(crate) const OP_RECORD_QUARANTINED: u8 = 2;

/// One delivery, as the inbox keeps it. List it among the program's
/// records.
#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(name = "worth.jobs.webhook_inbox", key(inbox), access = "owned")]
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
    /// What an admitted reply answers, from which recovery confirms it: the
    /// outbound effect's id and event id, or nothing for any other
    /// delivery. Required, so an entry written without it does not decode
    /// and is never taken for a delivery that answers nothing.
    reply: InlineBytes<REPLY_BYTES>,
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
#[worth(name = "worth.jobs.external_cursor", key(cursor), access = "owned")]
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
#[worth(name = "worth.jobs.webhook_reply", key(event), access = "owned")]
pub struct WebhookReply {
    event: InlineBytes<32>,
    inbox: InlineBytes<32>,
}

/// Opaque delivery envelope handed by `worth-jobs` to a provider's installed
/// `#[worth_query_host::action]` admit function, which passes it directly to
/// [`admit_direct`](crate::admit_direct) or
/// [`admit_staged`](crate::admit_staged).
#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "worth.jobs.webhook_delivery")]
pub struct WebhookDelivery {
    pub(crate) inbox: InlineBytes<32>,
    pub(crate) provider: BoundedString<64>,
    pub(crate) max_body_bytes: u64,
    pub(crate) reply_effect: Option<u64>,
    pub(crate) reply_event: Option<InlineBytes<32>>,
    pub(crate) intake_agent: Option<InlineBytes<16>>,
    pub(crate) intake_branch: Option<u64>,
    pub(crate) intake_grant: Option<InlineBytes<16>>,
}

fn encode_entity(id: EntityId) -> Result<InlineBytes<16>, Error> {
    Ok(InlineBytes::new(id.to_le_bytes())?)
}

pub(crate) fn decode_entity(bytes: &InlineBytes<16>) -> Result<EntityId, Error> {
    let raw: [u8; 16] = bytes.as_bytes().try_into().map_err(|_| Error::Corrupt)?;
    Ok(EntityId::from_le_bytes(raw))
}

impl WebhookDelivery {
    pub(crate) fn direct(
        key: InboxKey,
        provider: ProviderId,
        max_body_bytes: usize,
        reply: Option<Correlation>,
    ) -> Result<Self, Error> {
        let (reply_effect, reply_event) = match reply {
            Some(c) => (Some(c.effect), Some(InlineBytes::new(c.event)?)),
            None => (None, None),
        };
        Ok(Self {
            inbox: key.key()?,
            provider: BoundedString::new(provider.as_str())?,
            max_body_bytes: u64::try_from(max_body_bytes).map_err(|_| Error::InvalidConfig)?,
            reply_effect,
            reply_event,
            intake_agent: None,
            intake_branch: None,
            intake_grant: None,
        })
    }

    pub(crate) fn staged(
        key: InboxKey,
        provider: ProviderId,
        max_body_bytes: usize,
        agent: EntityId,
        branch: BranchId,
        grant: EntityId,
    ) -> Result<Self, Error> {
        Ok(Self {
            inbox: key.key()?,
            provider: BoundedString::new(provider.as_str())?,
            max_body_bytes: u64::try_from(max_body_bytes).map_err(|_| Error::InvalidConfig)?,
            reply_effect: None,
            reply_event: None,
            intake_agent: Some(encode_entity(agent)?),
            intake_branch: Some(branch.get()),
            intake_grant: Some(encode_entity(grant)?),
        })
    }

    pub(crate) fn reply(&self) -> Result<Option<Correlation>, Error> {
        match (self.reply_effect, &self.reply_event) {
            (Some(effect), Some(event)) => Ok(Some(Correlation {
                effect,
                event: event.as_bytes().try_into().map_err(|_| Error::Corrupt)?,
            })),
            (None, None) => Ok(None),
            _ => Err(Error::Corrupt),
        }
    }
}

/// Opaque return value of [`admit_direct`](crate::admit_direct) and
/// [`admit_staged`](crate::admit_staged).
pub struct WebhookAdmitOutput(pub(crate) (InboxStatus, Option<u64>));

/// Appends deliveries and records refusals, as the ingress principal, and
/// settles a staged provider's entries on `MAIN`. List it among the
/// program's actions; only this crate can construct or run it, and it writes
/// nothing but the inbox, its cursors and replies.
#[derive(WorthAction)]
#[worth(
    name = "worth.jobs.webhook_append",
    writes(WebhookInbox, ExternalCursor, WebhookReply),
    effect = external
)]
pub struct AppendWebhook {
    pub(crate) kind: u8,
    pub(crate) key: InlineBytes<32>,
    pub(crate) provider: Option<BoundedString<64>>,
    pub(crate) body: Option<InlineBytes<MAX_WEBHOOK_BODY>>,
    pub(crate) destination: u64,
    pub(crate) operation: u64,
    pub(crate) reason: u64,
    pub(crate) cursor: Option<InlineBytes<32>>,
    pub(crate) seq: u64,
    pub(crate) reply_effect: Option<u64>,
    pub(crate) reply_event: Option<InlineBytes<32>>,
    pub(crate) integration: Option<InlineBytes<16>>,
    pub(crate) intake_agent: Option<InlineBytes<16>>,
    pub(crate) intake_branch: Option<u64>,
    pub(crate) intake_grant: Option<InlineBytes<16>>,
    pub(crate) purpose: Option<u32>,
}

impl AppendWebhook {
    pub(crate) fn append(
        key: InboxKey,
        provider: ProviderId,
        body: &[u8],
        destination: u64,
        operation: u64,
    ) -> Result<Self, Error> {
        Ok(Self {
            kind: OP_APPEND,
            key: key.key()?,
            provider: Some(BoundedString::new(provider.as_str())?),
            body: Some(InlineBytes::new(body.to_vec())?),
            destination,
            operation,
            reason: 0,
            cursor: None,
            seq: 0,
            reply_effect: None,
            reply_event: None,
            integration: None,
            intake_agent: None,
            intake_branch: None,
            intake_grant: None,
            purpose: None,
        })
    }

    pub(crate) fn reject(key: InboxKey, reason: RejectReason) -> Result<Self, Error> {
        Ok(Self {
            kind: OP_REJECT,
            key: key.key()?,
            provider: None,
            body: None,
            destination: 0,
            operation: 0,
            reason: reason.code(),
            cursor: None,
            seq: 0,
            reply_effect: None,
            reply_event: None,
            integration: None,
            intake_agent: None,
            intake_branch: None,
            intake_grant: None,
            purpose: None,
        })
    }

    pub(crate) fn record_quarantined_parts(
        (key, cursor, seq): (InboxKey, [u8; 32], u64),
        reply: Option<Correlation>,
        integration: EntityId,
        (agent, branch, grant): (EntityId, BranchId, EntityId),
        purpose: PurposeId,
    ) -> Result<Self, Error> {
        let (reply_effect, reply_event) = match reply {
            Some(c) => (Some(c.effect), Some(InlineBytes::new(c.event)?)),
            None => (None, None),
        };
        Ok(Self {
            kind: OP_RECORD_QUARANTINED,
            key: key.key()?,
            provider: None,
            body: None,
            destination: 0,
            operation: 0,
            reason: 0,
            cursor: Some(InlineBytes::new(cursor)?),
            seq,
            reply_effect,
            reply_event,
            integration: Some(encode_entity(integration)?),
            intake_agent: Some(encode_entity(agent)?),
            intake_branch: Some(branch.get()),
            intake_grant: Some(encode_entity(grant)?),
            purpose: Some(purpose.get()),
        })
    }
}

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

    pub(crate) fn from_code(code: u64) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.code() == code)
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

    pub(crate) fn key(self) -> Result<InlineBytes<32>, Error> {
        Ok(InlineBytes::new(self.0)?)
    }
}

/// The key of `provider`'s cursor for external subject `subject`.
pub(crate) fn cursor_key(
    provider: ProviderId,
    subject: &[u8],
) -> Result<([u8; 32], InlineBytes<32>), Error> {
    let digest = Derivation::application("worth.jobs.webhook.cursor.v1")
        .framed(provider.as_str().as_bytes())
        .framed(subject)
        .finish();
    let key = InlineBytes::new(digest)?;
    Ok((digest, key))
}

impl WebhookInbox {
    pub(crate) fn accepted_named(
        key: InboxKey,
        provider: BoundedString<64>,
        now: Timestamp,
        body: &[u8],
    ) -> Result<Self, Error> {
        Ok(Self {
            inbox: InlineBytes::new(key.to_bytes())?,
            provider,
            received_at: now,
            body: InlineBytes::new(body.to_vec())?,
            state: ACCEPTED,
            seen_seq: 0,
            reason: 0,
            admitted_at: None,
            intake: None,
            reply: InlineBytes::new([])?,
        })
    }

    pub(crate) fn provider(&self) -> &str {
        self.provider.as_str()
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
        self.reply = match reply {
            Some(c) => InlineBytes::new([&c.effect.to_le_bytes()[..], &c.event].concat())?,
            None => InlineBytes::new([])?,
        };
        Ok(())
    }

    /// Persisted outbound reply correlation recorded at admission, if any.
    pub(crate) fn reply_correlation(&self) -> Result<Option<Correlation>, Error> {
        let stored = self.reply.as_bytes();
        if stored.is_empty() {
            return Ok(None);
        }
        let pair = stored.split_first_chunk::<8>();
        let (effect, event) = pair.ok_or(Error::Corrupt)?;
        Ok(Some(Correlation {
            effect: u64::from_le_bytes(*effect),
            event: event.try_into().map_err(|_| Error::Corrupt)?,
        }))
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
                reason: RejectReason::from_code(self.reason).ok_or(Error::UnknownWebhook)?,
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

    pub(crate) fn key(event: [u8; 32]) -> Result<InlineBytes<32>, Error> {
        Ok(InlineBytes::new(event)?)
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
