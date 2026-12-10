//! Signed inbound webhooks. A delivery is authenticated before anything
//! keyed is touched: its envelope headers parse, its signature verifies
//! under the tenant's key for the stated epoch over every signed field and
//! the body digest, and it is inside its signed validity window by the
//! home's clock. Only then is its idempotency key admitted, namespaced by
//! `(audience, endpoint, key_epoch, message_id)`, and the tenant's handler
//! run once through `Session::run_with_key` as the tenant's own principal
//! ([`receipt`] has the outcome rules).

mod envelope;
mod receipt;
mod signature;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use worth_query_host::{EntityId, Error as HostError, Timestamp, Write};

pub(crate) use envelope::ParsedEnvelope;
pub use envelope::WebhookEnvelope;
pub(crate) use receipt::{deliver, Verified};
pub use signature::{WebhookSignature, WebhookVerifier};

use crate::error::Error;
use crate::problem::ProblemKind;

/// The default longest signed validity window: five minutes.
const DEFAULT_VALIDITY_MICROS: i64 = 300_000_000;
/// The default clock skew tolerated on `issued_at`: thirty seconds.
const DEFAULT_SKEW_MICROS: i64 = 30_000_000;
const DEFAULT_MAX_BODY: usize = 1 << 20;

/// One sender (provider account or audience): the principal its
/// deliveries act as and its keys by epoch.
pub struct WebhookTenant {
    principal: EntityId,
    keys: BTreeMap<u32, WebhookVerifier>,
}

impl WebhookTenant {
    /// A tenant whose deliveries act as `principal`, a machine principal
    /// holding `Read` on the main branch and the writes its handler makes.
    /// Withdrawing that branch grant stops new runs and cached replays.
    pub fn new(principal: EntityId) -> Self {
        Self {
            principal,
            keys: BTreeMap::new(),
        }
    }

    /// Accepts signatures under `key` for `epoch`.
    #[must_use]
    pub fn key(mut self, epoch: u32, key: WebhookVerifier) -> Self {
        self.keys.insert(epoch, key);
        self
    }
}

/// One authenticated delivery, as the handler reads it.
pub struct WebhookDelivery<'a> {
    pub(crate) envelope: &'a ParsedEnvelope,
    pub(crate) body: &'a [u8],
}

impl WebhookDelivery<'_> {
    pub fn audience(&self) -> &str {
        &self.envelope.audience
    }

    pub fn message_id(&self) -> &str {
        &self.envelope.message_id
    }

    pub fn key_epoch(&self) -> u32 {
        self.envelope.epoch
    }

    pub fn issued_at(&self) -> Timestamp {
        Timestamp::from_unix_micros(self.envelope.issued)
    }

    pub fn expires_at(&self) -> Timestamp {
        Timestamp::from_unix_micros(self.envelope.expires)
    }

    pub fn body(&self) -> &[u8] {
        self.body
    }
}

pub(crate) type Handler<P> =
    dyn Fn(&WebhookDelivery<'_>, &mut Write<'_, P>) -> Result<(), HostError> + Send + Sync;

/// A webhook endpoint: its tenants, validity bounds and handler.
pub struct WebhookRoute<P> {
    tenants: BTreeMap<String, WebhookTenant>,
    validity: i64,
    skew: i64,
    max_body: usize,
    handler: Arc<Handler<P>>,
}

impl<P> WebhookRoute<P> {
    /// A route running `handler` once per authenticated message. A
    /// handler refusal that is the domain's (an invariant, a bad value, an
    /// authorization refusal) records a terminal rejection; one that is a
    /// race (a row not yet visible, contention, a stop) records nothing.
    pub fn new(
        handler: impl Fn(&WebhookDelivery<'_>, &mut Write<'_, P>) -> Result<(), HostError>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            tenants: BTreeMap::new(),
            validity: DEFAULT_VALIDITY_MICROS,
            skew: DEFAULT_SKEW_MICROS,
            max_body: DEFAULT_MAX_BODY,
            handler: Arc::new(handler),
        }
    }

    /// Accepts deliveries for `audience` from `tenant`.
    pub fn tenant(mut self, audience: &str, tenant: WebhookTenant) -> Result<Self, Error> {
        if !envelope::is_token(audience) {
            return Err(Error::Config {
                why: "a webhook audience is 1-128 of [A-Za-z0-9-._:]",
            });
        }
        if tenant.keys.is_empty() {
            return Err(Error::Config {
                why: "a webhook tenant needs at least one key epoch",
            });
        }
        self.tenants.insert(audience.to_owned(), tenant);
        Ok(self)
    }

    /// Refuses a delivery signed valid for longer than `validity`, or
    /// issued more than `skew` after the home's clock.
    #[must_use]
    pub fn validity(mut self, validity: Duration, skew: Duration) -> Self {
        let micros = |d: Duration| i64::try_from(d.as_micros()).unwrap_or(i64::MAX);
        self.validity = micros(validity);
        self.skew = micros(skew);
        self
    }

    #[must_use]
    pub fn max_body(mut self, bytes: usize) -> Self {
        self.max_body = bytes;
        self
    }

    pub(crate) fn max_body_bytes(&self) -> usize {
        self.max_body
    }

    /// The tenant and key `envelope` claims; `None` for an unknown
    /// audience or epoch, refused exactly like a bad signature.
    fn key_of(&self, envelope: &ParsedEnvelope) -> Option<(&WebhookTenant, &WebhookVerifier)> {
        let tenant = self.tenants.get(&envelope.audience)?;
        Some((tenant, tenant.keys.get(&envelope.epoch)?))
    }

    /// Authenticates `envelope` sent to `endpoint` with `body` at `now`:
    /// the tenant's key for its epoch verifies its signature, then its
    /// signed window holds `now`. Answers the tenant's principal and the
    /// signing input; reads no row, key or receipt.
    pub(crate) fn verify(
        &self,
        endpoint: &str,
        envelope: &ParsedEnvelope,
        body: &[u8],
        now: Timestamp,
    ) -> Result<(EntityId, Vec<u8>), ProblemKind> {
        let (tenant, key) = self.key_of(envelope).ok_or(ProblemKind::Unauthenticated)?;
        let input = envelope.signing_input(endpoint, body);
        match envelope.verifies(key, &input) && self.current(envelope, now) {
            true => Ok((tenant.principal, input)),
            false => Err(ProblemKind::Unauthenticated),
        }
    }

    pub(crate) fn handler(&self) -> &Handler<P> {
        self.handler.as_ref()
    }

    /// Whether `envelope` is inside its signed window at `now`.
    fn current(&self, envelope: &ParsedEnvelope, now: Timestamp) -> bool {
        let now = now.unix_micros();
        envelope.issued <= envelope.expires
            && envelope.expires.saturating_sub(envelope.issued) <= self.validity
            && envelope.issued <= now.saturating_add(self.skew)
            && now < envelope.expires
    }
}
