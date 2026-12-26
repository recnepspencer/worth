//! Stage 1 of the webhook inbox: `POST /webhooks/<provider>` reads at most
//! the provider's body limit, verifies a signature over the exact bytes,
//! holds the send time to the replay window on the home clock, and appends
//! the delivery to the inbox under the key of its provider and event, as
//! the ingress principal, in one commit that also sends its admission. The
//! commit reads the key first: a repeat delivery finds the entry and
//! appends nothing, and two racing ones serialize on it, so exactly one
//! appends; either way the sender is answered `200 OK` at once.
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::{HeaderMap, Method};
use worth_http::WorthHttpRouter;
use worth_query_decl::{Declares, Effect, WorthProgram};
use worth_query_host::{
    Ability, Draft, GovernanceTx, Grant, GrantTarget, Home, PrincipalId, PrincipalStatus, Rights,
    Run, MAIN,
};
use worth_value::DecodeBudget;

use crate::inbox::{AppendWebhook, InboxKey, InboxStatus, WebhookInbox, WebhookReply};
use crate::verify::WebhookVerifier;
use crate::webhook::{InboxDelivery, OutOfOrderPolicy, WebhookProgram, WorthWebhook};
use crate::wire::{self, Delivery, ProviderId, DEFAULT_MAX_BODY, DEFAULT_REPLAY_WINDOW};
use crate::{Error, Intakes, StagingPolicy};

/// The principal every provider's deliveries are appended as.
const INGRESS: &[u8] = b"worth.jobs.webhook.ingress";
/// The deepest nesting and most items one event may decode.
const EVENT_DEPTH: u16 = 32;
const EVENT_ITEMS: u64 = 1 << 14;

/// How a provider's deliveries are deduplicated.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dedupe {
    /// By the event id header, which every delivery must carry.
    EventId,
    /// By a digest of the body: a provider without event ids opts in.
    ContentHash,
}

/// How one provider is received.
// v2-guard: plain-data
pub struct WebhookConfig<V> {
    pub verifier: V,
    pub replay_window: Duration,
    pub max_body_bytes: usize,
    pub dedupe: Dedupe,
    /// Who admits the provider's events.
    pub integration_principal: PrincipalId,
}

impl<V> WebhookConfig<V> {
    /// A 256 KiB body limit, a ±300 s replay window and event-id dedupe.
    pub fn new(verifier: V, integration_principal: PrincipalId) -> Self {
        Self {
            verifier,
            replay_window: DEFAULT_REPLAY_WINDOW,
            max_body_bytes: DEFAULT_MAX_BODY,
            dedupe: Dedupe::EventId,
            integration_principal,
        }
    }
}

type Admit<P, H> = dyn Fn(
        &mut Draft<'_, P, <H as WorthWebhook>::Admit>,
        &<H as WorthWebhook>::Event,
    ) -> Result<(), Error>
    + Send
    + Sync;
type Stale<H> = dyn Fn(&<H as WorthWebhook>::Event, u64) + Send + Sync;

/// What admits one provider's events: its action's writes and, under
/// [`OutOfOrderPolicy::ReconcileFromProvider`], what a stale event does.
pub struct WebhookAdmission<P, H: WorthWebhook> {
    admit: Box<Admit<P, H>>,
    stale: Option<Box<Stale<H>>>,
}

impl<P, H: WorthWebhook> WebhookAdmission<P, H> {
    pub fn new(
        admit: impl Fn(&mut Draft<'_, P, H::Admit>, &H::Event) -> Result<(), Error>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            admit: Box::new(admit),
            stale: None,
        }
    }

    /// Hands each stale event and its subject's sequence to `reconcile`
    /// once its superseding commit lands. Required exactly when the
    /// provider reconciles from itself.
    pub fn reconcile_stale(
        mut self,
        reconcile: impl Fn(&H::Event, u64) + Send + Sync + 'static,
    ) -> Self {
        self.stale = Some(Box::new(reconcile));
        self
    }
}

/// The webhook ingress of one open home. Clones share it.
pub struct WorthWebhookIngress<P>(Arc<Ingress<P>>);

struct Ingress<P> {
    home: Home<P>,
    principal: PrincipalId,
    intakes: Intakes<P>,
}

impl<P> Clone for WorthWebhookIngress<P> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

/// The rights the ingress holds on `MAIN`: enough to append to the inbox.
fn inbox_rights() -> Rights {
    Rights::of(&[
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ])
}

impl<P: WebhookProgram> WorthWebhookIngress<P> {
    /// The ingress of `home`. Registers the ingress principal with
    /// `Enter`, `Commit`, `Read` and `Write` on `MAIN`: a home record needs
    /// them, and the one action it runs writes only the inbox. Registers
    /// the steward of staged providers' intakes too.
    pub fn open(home: Home<P>) -> Result<Self, Error> {
        let g = home.governance();
        let principal = g.register_principal(INGRESS)?;
        g.grant(&Grant::allow(
            g.grant_id(INGRESS),
            principal,
            inbox_rights(),
            GrantTarget::Branch(MAIN),
        ))?;
        let intakes = Intakes::open(home.clone(), crate::intake_records::delivery::<P>)?;
        let ingress = Ingress {
            home,
            principal,
            intakes,
        };
        Ok(Self(Arc::new(ingress)))
    }

    pub fn principal(&self) -> PrincipalId {
        self.0.principal
    }

    pub fn home(&self) -> &Home<P> {
        &self.0.home
    }

    /// The intake branches staged providers' events land on, to land or
    /// reject.
    pub fn intakes(&self) -> &Intakes<P> {
        &self.0.intakes
    }

    /// Whether a reply to the outbound webhook with event id `event` was
    /// recorded.
    pub(crate) fn replied(&self, event: [u8; 32]) -> Result<bool, Error> {
        let session = self.0.home.session(self.0.principal)?;
        Ok(session
            .record::<WebhookReply>(&WebhookReply::key(event)?)?
            .is_some())
    }

    /// Mounts provider `H`, verified by `config.verifier` and admitted
    /// through `admission`. Refused with [`Error::IngressOverPrivileged`]
    /// when the ingress principal holds any grant outside the inbox, and
    /// with [`Error::InvalidConfig`] for a limit or window out of range,
    /// a reconcile hook the provider's order policy does not call for or
    /// lacks, the ingress acting as the integration principal, or a staged
    /// provider's invalid policy or a quorum `MAIN`'s protection does not
    /// demand; and with [`Error::StagingOverPrivileged`] when a staged
    /// provider's integration principal holds a right on `MAIN` beyond
    /// its quarantine.
    pub fn mount<H: WorthWebhook, V: WebhookVerifier>(
        &self,
        config: WebhookConfig<V>,
        admission: WebhookAdmission<P, H>,
    ) -> Result<WebhookMount<P, H, V>, Error> {
        let staging = H::ADMISSION.staging()?;
        let provider = ProviderId::new(H::PROVIDER)?;
        let reconciles = H::ORDER == OutOfOrderPolicy::ReconcileFromProvider;
        let valid = (1..=wire::MAX_WEBHOOK_BODY).contains(&config.max_body_bytes)
            && reconciles == admission.stale.is_some()
            && config.integration_principal != self.0.principal
            && worth_query_host::Timestamp::whole_micros(config.replay_window).is_ok_and(|w| w > 0);
        self.require_mountable(valid, staging, config.integration_principal)?;
        let budget = DecodeBudget::new(config.max_body_bytes, EVENT_DEPTH, EVENT_ITEMS);
        Ok(WebhookMount(Arc::new(Mount {
            home: self.0.home.clone(),
            ingress: self.0.principal,
            provider,
            verifier: config.verifier,
            window: config.replay_window,
            max_body: config.max_body_bytes,
            dedupe: config.dedupe,
            integration: config.integration_principal,
            staging,
            intakes: self.0.intakes.clone(),
            budget,
            admit: admission.admit,
            stale: admission.stale,
        })))
    }

    /// Refuses an invalid configuration, an ingress holding more than the
    /// inbox needs, and a staged provider's integration principal holding
    /// more on `MAIN` than its quarantine allows.
    fn require_mountable(
        &self,
        valid: bool,
        staging: Option<StagingPolicy>,
        integration: PrincipalId,
    ) -> Result<(), Error> {
        if !valid {
            return Err(Error::InvalidConfig);
        }
        self.0.home.govern_read(|g| {
            self.require_least_privilege(g)?;
            match staging {
                Some(_) if g.protection(MAIN)?.forbids_direct_writes() => Err(Error::InvalidConfig),
                Some(policy) => Intakes::check_quarantine(g, policy, integration, MAIN),
                None => Ok(()),
            }
        })
    }

    /// Refuses unless the ingress principal is active and every grant
    /// reaching it, its own or a group's, read from one root, is its own
    /// grant on `MAIN` exactly as [`Self::open`] installed it, or a fork's
    /// inherited copy of that grant on another branch, with no more rights.
    /// Each is compared whole with the grant it must be, so a grant field
    /// added later is refused until it is decided here.
    fn require_least_privilege(&self, g: &mut GovernanceTx<'_, P, false>) -> Result<(), Error> {
        let principal = self.0.principal;
        let id = self.0.home.governance().grant_id(INGRESS);
        let reaching = g.grants_reaching(principal)?;
        let fits = |grant: &Grant| match grant.target() {
            GrantTarget::Branch(MAIN) => {
                *grant == Grant::allow(id, principal, inbox_rights(), GrantTarget::Branch(MAIN))
            }
            GrantTarget::Branch(branch) => {
                let rights = grant.rights();
                inbox_rights().covers(rights)
                    && *grant == Grant::allow(id, principal, rights, GrantTarget::Branch(branch))
            }
            GrantTarget::Entity(_) | GrantTarget::Scope(_) => false,
        };
        let on_main = reaching
            .iter()
            .filter(|grant| grant.target() == GrantTarget::Branch(MAIN))
            .count();
        let least = on_main == 1
            && reaching.iter().all(fits)
            && g.principal_status(principal)? == PrincipalStatus::Active;
        match least {
            true => Ok(()),
            false => Err(Error::IngressOverPrivileged),
        }
    }
}

/// One mounted provider. Clones share it.
pub struct WebhookMount<P, H: WorthWebhook, V>(pub(crate) Arc<Mount<P, H, V>>);

pub(crate) struct Mount<P, H: WorthWebhook, V> {
    pub home: Home<P>,
    pub ingress: PrincipalId,
    pub provider: ProviderId,
    verifier: V,
    window: Duration,
    max_body: usize,
    dedupe: Dedupe,
    pub integration: PrincipalId,
    pub staging: Option<StagingPolicy>,
    pub intakes: Intakes<P>,
    pub budget: DecodeBudget,
    pub admit: Box<Admit<P, H>>,
    pub stale: Option<Box<Stale<H>>>,
}

impl<P, H: WorthWebhook, V> Clone for WebhookMount<P, H, V> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

/// What the ingress answered one delivery.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WebhookReceipt {
    pub key: InboxKey,
    /// [`InboxStatus::Accepted`] when this delivery was appended, and
    /// [`InboxStatus::Deduplicated`] when the inbox already held it.
    pub status: InboxStatus,
}

impl<P, H, V> WebhookMount<P, H, V>
where
    P: WebhookProgram + Declares<Effect, InboxDelivery<H>>,
    H: WorthWebhook,
    V: WebhookVerifier,
{
    /// Receives one delivery: its body bounded, its signature verified
    /// over the exact bytes, its send time within the replay window, and
    /// then appended once.
    pub fn receive(&self, headers: &HeaderMap, body: &[u8]) -> Result<WebhookReceipt, Error> {
        let m = &*self.0;
        if body.len() > m.max_body {
            return Err(Error::BodyTooLarge);
        }
        let delivery = Delivery::parse(headers, V::HEADERS, body)?;
        m.verifier
            .verify(&delivery.content(), &delivery.signatures)?;
        if !wire::within(m.window, delivery.sent_at, m.home.clock()?) {
            return Err(Error::DeliveryOutsideWindow);
        }
        let key = match (m.dedupe, &delivery.event) {
            (Dedupe::EventId, Some(event)) => InboxKey::of_event(m.provider, event),
            (Dedupe::EventId, None) => return Err(Error::WebhookRefused),
            (Dedupe::ContentHash, _) => InboxKey::of_content(m.provider, body),
        };
        let status = m.append(key, body)?;
        Ok(WebhookReceipt { key, status })
    }

    /// Serves `POST <path>` on `router`, off the reactor; `path` must be
    /// `/webhooks/<provider>`. The route reads at most the provider's body
    /// limit before the handler runs.
    pub fn route(&self, router: &mut WorthHttpRouter<P>, path: &'static str) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        if path.strip_prefix("/webhooks/") != Some(self.0.provider.as_str()) {
            return Err(Error::InvalidConfig);
        }
        let mount = self.clone();
        let handler = move |parts: &http::request::Parts, body: Bytes, _, _: &_| {
            Ok(wire::reply(mount.receive(&parts.headers, &body)))
        };
        router
            .async_protocol_route(Method::POST, path, self.0.max_body, handler)
            .map_err(|_| Error::InvalidConfig)
    }
}

impl<P: WebhookProgram, H: WorthWebhook, V> WebhookMount<P, H, V> {
    /// Where the delivery under `key` stands.
    pub fn status(&self, key: InboxKey) -> Result<InboxStatus, Error> {
        self.0.entry(key)?.status()
    }
}

impl<P: WebhookProgram, H: WorthWebhook, V> Mount<P, H, V> {
    /// Appends `body` under `key` with its admission, once.
    fn append(&self, key: InboxKey, body: &[u8]) -> Result<InboxStatus, Error>
    where
        P: Declares<Effect, InboxDelivery<H>>,
    {
        let session = self.home.session(self.ingress)?;
        let at = key.key()?;
        let acted =
            session.try_act::<AppendWebhook, _, Error>(Run::Fresh, self.ingress, None, |d| {
                if d.record::<WebhookInbox>(&at)?.is_some() {
                    return Ok(InboxStatus::Deduplicated);
                }
                d.put_record(WebhookInbox::accepted(key, self.provider, d.now()?, body)?)?;
                d.send(&InboxDelivery::<H>::of(key))?;
                Ok(InboxStatus::Accepted)
            })?;
        Ok(acted.executed()?.0)
    }

    /// The delivery under `key` as the ingress reads it.
    pub fn entry(&self, key: InboxKey) -> Result<WebhookInbox, Error> {
        let session = self.home.session(self.ingress)?;
        let found = session.record::<WebhookInbox>(&key.key()?)?;
        Ok(found.ok_or(Error::UnknownWebhook)?.decode()?)
    }
}
