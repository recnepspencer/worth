//! Stage 2 of the webhook inbox: each appended delivery's admission is an
//! effect the home's worker dispatches, woken by the ingress commit and
//! retried by the effect ledger, with no loop of its own. The body decodes
//! within the provider's budget; a reply must name an outbound webhook
//! this home sent; and the event lands in one commit of the provider's
//! installed action as its integration principal, which re-reads the inbox
//! entry and its subject's cursor.
use worth_query_decl::lowering::{Action, Declares, Effect, WorthAction, Writes};
use worth_query_decl::PurposeId;
use worth_query_host::{BranchId, Draft, GrantTarget, InstalledAction, RefusalKind};
use worth_query_ops::{
    DriverOutcome, HomeWorkerBuilder, IdempotencyKey, OpsDraftExt, OpsHome, ReconcileOutcome,
};
use worth_value::{decode_admitted, DecodeBudget};

use crate::inbox::{
    cursor_key, decode_entity, Correlation, ExternalCursor, InboxKey, InboxStatus, RejectReason,
    WebhookDelivery, WebhookInbox, WebhookReply, OP_APPEND, OP_RECORD_QUARANTINED, OP_REJECT,
};
use crate::ingress::{Mount, WebhookMount, EVENT_DEPTH, EVENT_ITEMS};
use crate::outbound::outbound_event;
use crate::webhook::{InboxDelivery, WebhookProgram, WorthWebhook};
use crate::wire::ProviderId;
use crate::{AppendWebhook, Error};

/// Execute a direct (`Latest`) webhook delivery inside provider `H`'s installed
/// `#[worth_query_host::action]` function.
pub fn admit_direct<H>(
    d: &mut Draft<'_, H::Program, H::Admit>,
    delivery: WebhookDelivery,
) -> Result<InboxKey, Error>
where
    H: WorthWebhook,
    H::Program: WebhookProgram,
{
    let key_bytes: [u8; 32] = delivery
        .inbox
        .as_bytes()
        .try_into()
        .map_err(|_| Error::Corrupt)?;
    let key = InboxKey::from_bytes(key_bytes);
    if delivery.provider.as_str() != H::PROVIDER {
        return Err(Error::Corrupt);
    }
    let inbox = d
        .record::<WebhookInbox>(&delivery.inbox)?
        .ok_or(Error::UnknownWebhook)?;
    if inbox.provider() != H::PROVIDER {
        return Err(Error::Corrupt);
    }
    if !inbox.is_accepted() {
        return Ok(key);
    }
    let max_body = usize::try_from(delivery.max_body_bytes).map_err(|_| Error::Corrupt)?;
    let budget = DecodeBudget::new(max_body, EVENT_DEPTH, EVENT_ITEMS);
    let event = decode_admitted::<H::Event>(inbox.body(), budget).map_err(|_| Error::Corrupt)?;
    let provider = ProviderId::new(H::PROVIDER)?;
    let version = H::version(&event);
    let (cursor, cursor_at) = cursor_key(provider, &version.subject)?;
    let reads = Reads {
        key,
        inbox_at: delivery.inbox.clone(),
        cursor,
        cursor_at,
        seq: version.seq,
    };
    let expected_reply = H::correlation(&event);
    let delivery_reply = delivery.reply()?;
    if delivery_reply != expected_reply {
        return Err(Error::Corrupt);
    }
    let reply = expected_reply;
    let seen = d
        .record::<ExternalCursor>(&reads.cursor_at)?
        .map(|c| c.last_seq());
    match seen.filter(|&seen| reads.seq <= seen) {
        Some(seen) => supersede(d, inbox, seen)?,
        None => {
            H::admit(d, &event)?;
            book(d, inbox, (&reads, reply), None)?
        }
    };
    Ok(key)
}

impl<P, H, V> WebhookMount<P, H, V>
where
    P: WebhookProgram + Declares<Action, H::Admit> + Declares<Effect, InboxDelivery<H>>,
    H: WorthWebhook<Program = P>,
    V: Send + Sync + 'static,
{
    /// Admits the delivery under `key`, once, and answers where it stands.
    /// A delivery already settled answers its settlement and lands nothing.
    pub fn admit(&self, key: InboxKey) -> Result<InboxStatus, Error> {
        self.0.admit(key)
    }

    /// Drains the provider's admissions on `worker`. A malformed body
    /// fails its admission effect for good, so the ledger never sends it
    /// again; every other settled delivery completes it, and one a full
    /// staging policy left accepted is sent again.
    pub fn serve<'a>(&self, worker: HomeWorkerBuilder<'a, P>) -> HomeWorkerBuilder<'a, P> {
        let (sends, probes) = (self.clone(), self.clone());
        worker
            .on_effect::<InboxDelivery<H>>(move |_, delivery| match sends.admit(delivery.key()) {
                Ok(InboxStatus::Rejected {
                    reason: RejectReason::Malformed,
                }) => Ok(DriverOutcome::Failed),
                Ok(_) => Ok(DriverOutcome::Completed),
                Err(Error::StagingFull) => Ok(DriverOutcome::Uncertain),
                Err(error) => Err(error.into()),
            })
            .on_reconcile::<InboxDelivery<H>>(move |_, delivery| {
                let key = delivery.key();
                match probes.0.reconcile_entry(key)? {
                    InboxStatus::Accepted => Ok(ReconcileOutcome::ProvenNotExecuted),
                    InboxStatus::Deduplicated
                    | InboxStatus::Superseded { .. }
                    | InboxStatus::Admitted { .. }
                    | InboxStatus::Quarantined { .. }
                    | InboxStatus::Rejected { .. } => Ok(ReconcileOutcome::Confirmed),
                }
            })
    }
}

/// What the admission commit came to, and the cursor a stale delivery met.
pub(crate) type Landed = (InboxStatus, Option<u64>);

impl<P, H, V> Mount<P, H, V>
where
    P: WebhookProgram + Declares<Action, H::Admit>,
    H: WorthWebhook<Program = P>,
{
    fn admit(&self, key: InboxKey) -> Result<InboxStatus, Error> {
        let entry = self.entry(key)?;
        if !entry.is_accepted() {
            let status = self.resealed(key, entry.status()?)?;
            self.confirm_reply_if_needed(&entry, status)?;
            return Ok(status);
        }
        let Ok(event) = decode_admitted::<H::Event>(entry.body(), self.budget) else {
            return self.reject(key, RejectReason::Malformed);
        };
        let reply = H::correlation(&event);
        let reply_target = match reply {
            Some(correlation) => match self.answers(correlation)? {
                Some(idempotency) => Some((correlation.effect, idempotency)),
                None => return self.reject(key, RejectReason::UnknownCorrelation),
            },
            None => None,
        };
        let landed = match self.staging {
            Some(policy) => {
                let digest = InboxKey::of_content(self.provider, entry.body()).to_bytes();
                self.quarantine(policy, key, &event, digest, reply)
            }
            None => self.land(key, reply),
        };
        match landed {
            Ok((status, seen)) => {
                if let Some((effect, idempotency)) = reply_target
                    && matches!(
                        status,
                        InboxStatus::Admitted { .. } | InboxStatus::Quarantined { .. }
                    )
                {
                    self.confirm_effect(effect, &idempotency)?;
                }
                if let (Some(seen), Some(reconcile)) = (seen, &self.stale) {
                    reconcile(&event, seen);
                }
                Ok(status)
            }
            Err(Error::Home(error)) if error.kind() == RefusalKind::Authz => {
                self.reject(key, RejectReason::Authority)
            }
            Err(error) => Err(error),
        }
    }

    fn reconcile_entry(&self, key: InboxKey) -> Result<InboxStatus, Error> {
        let entry = self.entry(key)?;
        let status = self.resealed(key, entry.status()?)?;
        self.confirm_reply_if_needed(&entry, status)?;
        Ok(status)
    }

    /// Confirms the outbound effect a settled reply answered, from the
    /// correlation its admission persisted rather than its body, which a
    /// budget lowered since may no longer decode.
    fn confirm_reply_if_needed(
        &self,
        entry: &WebhookInbox,
        status: InboxStatus,
    ) -> Result<(), Error> {
        if !matches!(
            status,
            InboxStatus::Admitted { .. } | InboxStatus::Quarantined { .. }
        ) {
            return Ok(());
        }
        let Some(correlation) = entry.reply_correlation()? else {
            return Ok(());
        };
        let record = OpsHome::new(&self.home).effect(correlation.effect)?;
        let idempotency = record.intent().key(self.home.home_id());
        if outbound_event(&idempotency) != correlation.event {
            return Err(Error::Corrupt);
        }
        self.confirm_effect(correlation.effect, &idempotency)
    }

    /// The admission commit on `MAIN`, as the integration principal acting
    /// for the provider's purpose.
    fn land(&self, key: InboxKey, reply: Option<Correlation>) -> Result<Landed, Error> {
        let session = self
            .home
            .session(self.integration)?
            .with_purpose(Some(H::PURPOSE));
        let delivery = WebhookDelivery::direct(key, self.provider, self.max_body, reply)?;
        let made = <<H::Admit as WorthAction>::Basis as crate::basis::AdmissionBasis<
            P,
            H::Admit,
        >>::direct(&session, H::action(delivery))?;
        self.landed(made)
    }

    pub(crate) fn landed(&self, key: InboxKey) -> Result<Landed, Error> {
        let status = self.entry(key)?.status()?;
        let seen = if let InboxStatus::Superseded { seen_seq } = status {
            Some(seen_seq)
        } else {
            None
        };
        Ok((status, seen))
    }

    /// What an admission commit of the delivery under `key` reads.
    pub(crate) fn reads(&self, key: InboxKey, event: &H::Event) -> Result<Reads, Error> {
        let version = H::version(event);
        let (cursor, cursor_at) = cursor_key(self.provider, &version.subject)?;
        Ok(Reads {
            key,
            inbox_at: key.key()?,
            cursor,
            cursor_at,
            seq: version.seq,
        })
    }
}

/// The records an admission commit reads, and the event's sequence.
pub(crate) struct Reads {
    pub key: InboxKey,
    pub(crate) inbox_at: worth_query_decl::InlineBytes<32>,
    pub(crate) cursor: [u8; 32],
    pub(crate) cursor_at: worth_query_decl::InlineBytes<32>,
    pub(crate) seq: u64,
}

/// Where an admission commit finds its delivery.
pub(crate) enum Opened {
    /// Owed, and above its subject's cursor.
    Owed(WebhookInbox),
    /// At or below its subject's cursor, at `seen`.
    Stale(WebhookInbox, u64),
    /// Settled already.
    Settled(InboxStatus),
}

/// The delivery `reads` names as the commit `d` finds it.
pub(crate) fn opened<P: WebhookProgram, A>(
    d: &mut Draft<'_, P, A>,
    reads: &Reads,
) -> Result<Opened, Error>
where
    A: WorthAction + Writes<WebhookInbox> + Writes<ExternalCursor>,
{
    let inbox = d
        .record::<WebhookInbox>(&reads.inbox_at)?
        .ok_or(Error::UnknownWebhook)?;
    if !inbox.is_accepted() {
        return Ok(Opened::Settled(inbox.status()?));
    }
    let seen = d
        .record::<ExternalCursor>(&reads.cursor_at)?
        .map(|c| c.last_seq());
    Ok(match seen.filter(|&seen| reads.seq <= seen) {
        Some(seen) => Opened::Stale(inbox, seen),
        None => Opened::Owed(inbox),
    })
}

/// Marks a stale delivery superseded, leaving domain state alone.
pub(crate) fn supersede<P: WebhookProgram, A: WorthAction + Writes<WebhookInbox>>(
    d: &mut Draft<'_, P, A>,
    mut inbox: WebhookInbox,
    seen: u64,
) -> Result<Landed, Error> {
    inbox.supersede(seen);
    d.put_record(inbox)?;
    Ok((InboxStatus::Superseded { seen_seq: seen }, Some(seen)))
}

/// Records an admitted delivery: its subject's cursor at its sequence, a
/// reply to outbound event `reply` once, and the entry admitted, onto
/// `intake` when staged.
pub(crate) fn book<P, A>(
    d: &mut Draft<'_, P, A>,
    mut inbox: WebhookInbox,
    (reads, reply): (&Reads, Option<Correlation>),
    intake: Option<BranchId>,
) -> Result<Landed, Error>
where
    P: WebhookProgram,
    A: WorthAction + Writes<WebhookInbox> + Writes<ExternalCursor> + Writes<WebhookReply>,
{
    d.put_record(ExternalCursor::at(reads.cursor, reads.seq)?)?;
    if let Some(correlation) = reply
        && d.record::<WebhookReply>(&WebhookReply::key(correlation.event)?)?
            .is_none()
    {
        d.put_record(WebhookReply::of(correlation.event, reads.key)?)?;
    }
    let at = d.now()?;
    inbox.admit(at, intake, reply)?;
    let status = inbox.status()?;
    d.put_record(inbox)?;
    Ok((status, None))
}

impl<P: WebhookProgram, H: WorthWebhook, V> Mount<P, H, V> {
    /// Rejects the delivery under `key` for `reason`, as the ingress, if it
    /// is still owed; answers where it stands.
    fn reject(&self, key: InboxKey, reason: RejectReason) -> Result<InboxStatus, Error> {
        let session = self.home.session(self.ingress)?;
        session.execute_checked(
            &session
                .plan(AppendWebhook::reject(key, reason)?)
                .map_err(worth_query_host::Error::from)?,
            None,
            |_| Ok::<(), Error>(()),
        )?;
        self.entry(key)?.status()
    }

    /// Whether `correlation` names an outbound webhook this home sent: its
    /// event id must be the one the effect's own idempotency key gives, so
    /// a reply cannot name an effect by id alone.
    fn answers(&self, correlation: Correlation) -> Result<Option<IdempotencyKey>, Error> {
        match OpsHome::new(&self.home).effect(correlation.effect) {
            Ok(record) => {
                let key = record.intent().key(self.home.home_id());
                let matches =
                    record.state().was_sent() && outbound_event(&key) == correlation.event;
                Ok(matches.then_some(key))
            }
            Err(error) if error.kind() == RefusalKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Reports the correlated outbound effect confirmed immediately after
    /// the reply's admission commit; propagates errors so recovery retries.
    fn confirm_effect(&self, effect: u64, key: &IdempotencyKey) -> Result<(), Error> {
        OpsHome::new(&self.home).confirm_effect(effect, key)?;
        Ok(())
    }
}

impl<P: WebhookProgram> InstalledAction<P> for AppendWebhook {
    type Made = Option<InboxKey>;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let key_bytes: [u8; 32] = input
            .key
            .as_bytes()
            .try_into()
            .map_err(|_| Error::Corrupt)?;
        let key = InboxKey::from_bytes(key_bytes);
        match input.kind {
            OP_APPEND => {
                if d.record::<WebhookInbox>(&input.key)?.is_some() {
                    return Ok(None);
                }
                let provider = input.provider.ok_or(Error::Corrupt)?;
                let body = input.body.ok_or(Error::Corrupt)?;
                d.put_record(WebhookInbox::accepted_named(
                    key,
                    provider,
                    d.now()?,
                    body.as_bytes(),
                )?)?;
                let payload = crate::webhook::encode_inbox_delivery(key_bytes)?;
                d.send_declared_effect(input.destination, input.operation, payload)?;
                Ok(Some(key))
            }
            OP_REJECT => {
                let reason = RejectReason::from_code(input.reason).ok_or(Error::Corrupt)?;
                let mut inbox = d
                    .record::<WebhookInbox>(&input.key)?
                    .ok_or(Error::UnknownWebhook)?;
                if inbox.is_accepted() {
                    inbox.reject(reason);
                    d.put_record(inbox.clone())?;
                }
                Ok(Some(key))
            }
            OP_RECORD_QUARANTINED => {
                let cursor_inline = input.cursor.ok_or(Error::Corrupt)?;
                let cursor: [u8; 32] = cursor_inline
                    .as_bytes()
                    .try_into()
                    .map_err(|_| Error::Corrupt)?;
                let reads = Reads {
                    key,
                    inbox_at: input.key,
                    cursor,
                    cursor_at: cursor_inline,
                    seq: input.seq,
                };
                let reply = match (input.reply_effect, input.reply_event) {
                    (Some(effect), Some(ev)) => Some(Correlation {
                        effect,
                        event: ev.as_bytes().try_into().map_err(|_| Error::Corrupt)?,
                    }),
                    (None, None) => None,
                    _ => return Err(Error::Corrupt),
                };
                let integration = decode_entity(&input.integration.ok_or(Error::Corrupt)?)?;
                let agent = decode_entity(&input.intake_agent.ok_or(Error::Corrupt)?)?;
                let branch = BranchId::new(input.intake_branch.ok_or(Error::Corrupt)?);
                let grant = decode_entity(&input.intake_grant.ok_or(Error::Corrupt)?)?;
                let purpose = PurposeId::new(input.purpose.ok_or(Error::Corrupt)?);
                match opened(d, &reads)? {
                    Opened::Owed(inbox) => {
                        d.require(worth_query_host::Precondition::PrincipalActive(integration))?;
                        d.require(worth_query_host::Precondition::GrantStands {
                            subject: agent,
                            target: GrantTarget::Branch(branch),
                            grant,
                            purpose: Some(purpose),
                        })?;
                        book(d, inbox, (&reads, reply), Some(branch))
                    }
                    Opened::Stale(inbox, seen) => supersede(d, inbox, seen),
                    Opened::Settled(status) => Ok((status, None)),
                }?;
                Ok(Some(key))
            }
            _ => Err(Error::Corrupt),
        }
    }
}
