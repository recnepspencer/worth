//! Outbound webhooks: an ordinary effect, sent in its action's commit, that
//! the home's worker signs at dispatch. Its body is the effect's canonical
//! encoding; its event id derives from the effect's idempotency key, so
//! every attempt carries the same id and a receiver deduplicates them; its
//! time is the home clock's; and it is signed by ML-DSA-65 and Ed25519
//! together, with an optional HMAC-SHA256 header for receivers that check
//! only that. An environment fork's effects are inert, so a fork never
//! sends one. A reply webhook naming the effect and its event id confirms
//! it (see [`Correlation`](crate::Correlation)).
use std::sync::Arc;

use aws_lc_rs::hmac;
use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue};
use worth_query_decl::{Declares, Effect};
use worth_query_host::{
    Derivation, Dispatch, DriverOutcome, HomeWorkerBuilder, IdempotencyKey, ReconcileOutcome,
    WorthEffect,
};
use worth_sso::HybridSigningKey;
use worth_value::{encode_column, KeyProvider};

use crate::ingress::WorthWebhookIngress;
use crate::serve::failed;
use crate::verify::{open_key, HmacAlg, SealedSecret, WEBHOOK_DOMAIN};
use crate::webhook::WebhookProgram;
use crate::wire::{encode_signature, signed_content, whole_seconds, WebhookHeaders};
use crate::Error;

/// The header naming the effect an outbound webhook carries.
pub const EFFECT_HEADER: &str = "x-worth-effect";

/// The keys that sign outbound webhooks.
pub struct OutboundSigner {
    key: HybridSigningKey,
    legacy: Option<hmac::Key>,
}

impl OutboundSigner {
    pub fn new(key: HybridSigningKey) -> Self {
        Self { key, legacy: None }
    }

    /// Also tags each webhook with HMAC-SHA256 under the secret `sealed`
    /// holds, in the Standard Webhooks headers, for legacy receivers.
    pub fn with_legacy_hmac(
        mut self,
        provider: &dyn KeyProvider,
        sealed: SealedSecret<'_>,
    ) -> Result<Self, Error> {
        self.legacy = Some(open_key(HmacAlg::Sha256, provider, sealed)?);
        Ok(self)
    }
}

/// One signed outbound webhook, ready to post.
// v2-guard: plain-data
pub struct SignedWebhook {
    /// The ledger id of the effect it carries.
    pub effect: u64,
    /// Its event id, which a reply names to confirm it.
    pub event: [u8; 32],
    pub headers: HeaderMap,
    pub body: Bytes,
}

/// The outbound webhooks of one open home. Clones share it.
pub struct OutboundWebhooks<P>(Arc<(WorthWebhookIngress<P>, OutboundSigner)>);

impl<P> Clone for OutboundWebhooks<P> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<P: WebhookProgram> OutboundWebhooks<P> {
    /// Webhooks of the home `ingress` receives replies for.
    pub fn new(ingress: &WorthWebhookIngress<P>, signer: OutboundSigner) -> Self {
        Self(Arc::new((ingress.clone(), signer)))
    }

    /// Signs each claimed `W` on `worker` and hands it to `deliver`, whose
    /// outcome the ledger records. A status question about one confirms it
    /// once a reply naming its event id was recorded, and otherwise leaves
    /// it uncertain until one is or the ledger's questions are spent.
    pub fn serve<'a, W: WorthEffect>(
        &self,
        worker: HomeWorkerBuilder<'a, P>,
        deliver: impl Fn(SignedWebhook) -> Result<DriverOutcome, Error> + Send + Sync + 'static,
    ) -> HomeWorkerBuilder<'a, P>
    where
        P: Declares<Effect, W>,
    {
        let (outbound, probes) = (self.clone(), self.clone());
        worker
            .on_effect::<W>(move |send, message| {
                outbound
                    .sign(send, message)
                    .and_then(&deliver)
                    .unwrap_or_else(|error| failed(&error, DriverOutcome::Uncertain))
            })
            .on_reconcile::<W>(move |probe, _| {
                match probes.0 .0.replied(outbound_event(probe.key())) {
                    Ok(true) => ReconcileOutcome::Confirmed,
                    Ok(false) => ReconcileOutcome::StillUncertain,
                    Err(error) => failed(&error, ReconcileOutcome::StillUncertain),
                }
            })
    }

    fn sign<W: WorthEffect>(
        &self,
        send: &Dispatch<'_>,
        message: &W,
    ) -> Result<SignedWebhook, Error> {
        let (ingress, signer) = &*self.0;
        let home = ingress.home();
        let body = encode_column(message)?.into_vec();
        let event = outbound_event(send.key());
        let id = hex(&event);
        let seconds = whole_seconds(home.clock()?);
        let content = signed_content(&id, seconds, &body);
        let signature = signer.key.sign_in_domain(WEBHOOK_DOMAIN, &content)?;
        let kid = signer.key.key_id();
        let effect = send.pin().effect();
        let mut headers = HeaderMap::new();
        let worth = WebhookHeaders::WORTH;
        let signature = format!("v1,kid={kid},sig={}", encode_signature(&signature));
        let mut fields = vec![
            (worth.event_id, id.clone()),
            (worth.timestamp, seconds.to_string()),
            (worth.signature, signature),
            (EFFECT_HEADER, effect.to_string()),
            ("idempotency-key", id.clone()),
            ("content-type", "application/octet-stream".to_owned()),
        ];
        if let Some(legacy) = &signer.legacy {
            let standard = WebhookHeaders::STANDARD;
            let tag = hmac::sign(legacy, &content);
            fields.push((standard.event_id, id));
            fields.push((standard.timestamp, seconds.to_string()));
            fields.push((
                standard.signature,
                format!("v1,{}", encode_signature(tag.as_ref())),
            ));
        }
        for (name, value) in fields {
            let value = HeaderValue::try_from(value).map_err(|_| Error::InvalidConfig)?;
            headers.insert(HeaderName::from_static(name), value);
        }
        Ok(SignedWebhook {
            effect,
            event,
            headers,
            body: Bytes::from(body),
        })
    }
}

/// The event id an outbound webhook carrying the effect keyed `key` has.
pub(crate) fn outbound_event(key: &IdempotencyKey) -> [u8; 32] {
    Derivation::application("worth.jobs.webhook.outbound.v1")
        .fixed(&key.home.to_bytes())
        .u64(key.destination)
        .u64(key.operation)
        .fixed(&key.payload_digest)
        .finish()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
