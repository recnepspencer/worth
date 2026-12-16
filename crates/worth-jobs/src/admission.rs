//! Stage 2 of the webhook inbox: each appended delivery's admission is an
//! effect the home's worker dispatches, woken by the ingress commit and
//! retried by the effect ledger, with no loop of its own. The body decodes
//! within the provider's budget; a reply is first recorded against the
//! outbound webhook it answers, whose effect's next status question
//! confirms it; and the event lands in one commit of the provider's
//! action as its integration principal, which re-reads the inbox entry and
//! its subject's cursor: a delivery already settled lands nothing, one at
//! or below the cursor is marked superseded and leaves domain state alone,
//! and a higher sequence landing meanwhile moves what the commit read, so
//! it runs again and is superseded rather than clobbering the newer state.
use worth_query_decl::{Action, Declares, Effect, Writes};
use worth_query_host::{DriverOutcome, HomeWorkerBuilder, ReconcileOutcome, RefusalKind, Run};
use worth_value::decode_admitted;

use crate::inbox::{
    cursor_key, ExternalCursor, InboxKey, InboxStatus, RejectReason, WebhookInbox, WebhookReply,
};
use crate::ingress::{Mount, WebhookMount};
use crate::outbound::outbound_event;
use crate::serve::failed;
use crate::webhook::{Correlation, InboxDelivery, WebhookProgram, WorthWebhook};
use crate::{AppendWebhook, Error};

impl<P, H, V> WebhookMount<P, H, V>
where
    P: WebhookProgram + Declares<Action, H::Admit> + Declares<Effect, InboxDelivery<H>>,
    H: WorthWebhook,
    H::Admit: Writes<WebhookInbox> + Writes<ExternalCursor>,
    V: Send + Sync + 'static,
{
    /// Admits the delivery under `key`, once, and answers where it stands.
    /// A delivery already settled answers its settlement and lands nothing.
    pub fn admit(&self, key: InboxKey) -> Result<InboxStatus, Error> {
        self.0.admit(key)
    }

    /// Drains the provider's admissions on `worker`. A malformed body
    /// fails its admission effect for good, so the ledger never sends it
    /// again; every other settled delivery completes it.
    pub fn serve<'a>(&self, worker: HomeWorkerBuilder<'a, P>) -> HomeWorkerBuilder<'a, P> {
        let (sends, probes) = (self.clone(), self.clone());
        worker
            .on_effect::<InboxDelivery<H>>(move |_, delivery| match sends.admit(delivery.key()) {
                Ok(InboxStatus::Rejected {
                    reason: RejectReason::Malformed,
                }) => DriverOutcome::Failed,
                Ok(_) => DriverOutcome::Completed,
                Err(error) => failed(&error, DriverOutcome::Uncertain),
            })
            .on_reconcile::<InboxDelivery<H>>(move |_, delivery| {
                // The admission is one commit: an entry still accepted
                // landed nothing, so sending it again is safe.
                match probes.status(delivery.key()) {
                    Ok(InboxStatus::Accepted) => ReconcileOutcome::ProvenNotExecuted,
                    Ok(_) => ReconcileOutcome::Confirmed,
                    Err(error) => failed(&error, ReconcileOutcome::StillUncertain),
                }
            })
    }
}

/// What the admission commit came to, and the cursor a stale delivery met.
type Landed = (InboxStatus, Option<u64>);

impl<P, H, V> Mount<P, H, V>
where
    P: WebhookProgram + Declares<Action, H::Admit>,
    H: WorthWebhook,
    H::Admit: Writes<WebhookInbox> + Writes<ExternalCursor>,
{
    fn admit(&self, key: InboxKey) -> Result<InboxStatus, Error> {
        let entry = self.entry(key)?;
        if !entry.is_accepted() {
            return entry.status();
        }
        let Ok(event) = decode_admitted::<H::Event>(entry.body(), self.budget) else {
            return self.settle(key, Settle::Reject(RejectReason::Malformed));
        };
        if let Some(correlation) = H::correlation(&event) {
            let settle = match self.answers(correlation)? {
                true => Settle::Reply(correlation.event),
                false => Settle::Reject(RejectReason::UnknownCorrelation),
            };
            let status = self.settle(key, settle)?;
            if status != InboxStatus::Accepted {
                return Ok(status);
            }
        }
        match self.land(key, &event) {
            Ok((status, Some(seen))) => {
                if let Some(reconcile) = &self.stale {
                    reconcile(&event, seen);
                }
                Ok(status)
            }
            Ok((status, None)) => Ok(status),
            Err(Error::Home(error)) if error.kind() == RefusalKind::Authz => {
                self.settle(key, Settle::Reject(RejectReason::Authority))
            }
            Err(error) => Err(error),
        }
    }

    /// The admission commit, as the integration principal acting for the
    /// provider's purpose.
    fn land(&self, key: InboxKey, event: &H::Event) -> Result<Landed, Error> {
        let version = H::version(event);
        let (cursor, cursor_at) = cursor_key(self.provider, &version.subject)?;
        let inbox_at = key.key()?;
        let session = self
            .home
            .session(self.integration)?
            .with_purpose(Some(H::PURPOSE));
        let acted =
            session.try_act::<H::Admit, _, Error>(Run::Fresh, self.integration, None, |d| {
                let mut inbox = d
                    .record::<WebhookInbox>(&inbox_at)?
                    .ok_or(Error::UnknownWebhook)?;
                if !inbox.is_accepted() {
                    return Ok((inbox.status()?, None));
                }
                let seen = d
                    .record::<ExternalCursor>(&cursor_at)?
                    .map(|c| c.last_seq());
                if let Some(seen) = seen.filter(|&seen| version.seq <= seen) {
                    inbox.supersede(seen);
                    d.put_record(inbox)?;
                    return Ok((InboxStatus::Superseded { seen_seq: seen }, Some(seen)));
                }
                (self.admit)(d, event)?;
                d.put_record(ExternalCursor::at(cursor, version.seq)?)?;
                let at = d.now()?;
                inbox.admit(at);
                d.put_record(inbox)?;
                Ok((InboxStatus::Admitted { at }, None))
            })?;
        Ok(acted.executed()?.0)
    }
}

/// What the ingress records on an owed delivery before its admission.
#[derive(Clone, Copy)]
enum Settle {
    /// It answers the outbound webhook with this event id.
    Reply([u8; 32]),
    Reject(RejectReason),
}

impl<P: WebhookProgram, H: WorthWebhook, V> Mount<P, H, V> {
    /// Records `settle` on the delivery under `key`, as the ingress, if it
    /// is still owed; answers where it stands. A reply is recorded under
    /// its outbound event id, once, and leaves the delivery owed.
    fn settle(&self, key: InboxKey, settle: Settle) -> Result<InboxStatus, Error> {
        let session = self.home.session(self.ingress)?;
        let at = key.key()?;
        let acted =
            session.try_act::<AppendWebhook, _, Error>(Run::Fresh, self.ingress, None, |d| {
                let mut inbox = d
                    .record::<WebhookInbox>(&at)?
                    .ok_or(Error::UnknownWebhook)?;
                if !inbox.is_accepted() {
                    return inbox.status();
                }
                match settle {
                    Settle::Reply(event) => {
                        if d.record::<WebhookReply>(&WebhookReply::key(event)?)?
                            .is_none()
                        {
                            d.put_record(WebhookReply::of(event, key)?)?;
                        }
                    }
                    Settle::Reject(reason) => {
                        inbox.reject(reason);
                        d.put_record(inbox.clone())?;
                    }
                }
                inbox.status()
            })?;
        Ok(acted.executed()?.0)
    }

    /// Whether `correlation` names an outbound webhook this home sent: its
    /// event id must be the one the effect's own idempotency key gives, so
    /// a reply cannot name an effect by id alone.
    fn answers(&self, correlation: Correlation) -> Result<bool, Error> {
        match self.home.effects().effect(correlation.effect) {
            Ok(record) => {
                let key = record.intent().key(self.home.home_id());
                Ok(record.state().was_sent() && outbound_event(&key) == correlation.event)
            }
            Err(error) if error.kind() == RefusalKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}
