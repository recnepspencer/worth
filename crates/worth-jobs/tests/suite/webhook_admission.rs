//! Stage 2: each appended delivery is admitted once, by the home's worker,
//! in its subject's sequence order: a stale one is superseded and leaves
//! domain state alone, a malformed one is rejected and never retried, one
//! whose principal no longer holds its rights is rejected, and an undo on
//! `MAIN` never lets a sender's retry land it again.
use std::sync::{Arc, Mutex};

use worth_jobs::{
    AdmissionMode, Error, ExternalVersion, InboxKey, InboxStatus, OutOfOrderPolicy, RejectReason,
    WebhookConfig, WebhookDelivery, WebhookMount, WorthWebhook,
};
use worth_query_decl::PurposeId;
use worth_query_host::GrantTarget;
use worth_query_ops::EffectState;

use super::webhook_world::{
    paid, record, signed, Billing, InvoicePaid, RecordMirror, Shop, Test, World, BILLING, SECRET,
};

fn send<V: worth_jobs::WebhookVerifier>(
    w: &World,
    mount: &WebhookMount<Shop, Billing, V>,
    invoice: u64,
    seq: u64,
) -> Test<InboxKey> {
    let body = paid(invoice, seq)?;
    let sent = signed(
        SECRET,
        &format!("inv{invoice}_seq{seq}"),
        w.seconds()?,
        &body,
    )?;
    Ok(mount.receive(&sent, &body)?.key)
}

#[test]
fn out_of_order_deliveries_land_only_in_increasing_sequence() -> Test {
    let w = World::new()?;
    let mount = w.billing(w.hmac(SECRET, None)?)?;
    let mut worker = w.worker(&mount)?;
    let mut keys = Vec::new();
    for seq in [5, 3, 4, 6, 2] {
        keys.push((seq, send(&w, &mount, 1, seq)?));
        worker.drain_due()?;
    }
    // Another invoice keeps its own order.
    send(&w, &mount, 2, 1)?;
    worker.drain_due()?;
    assert_eq!(w.payments()?, [(2, 1), (1, 5), (1, 6)]);
    let statuses: Vec<_> = keys
        .iter()
        .map(|(seq, key)| Ok((*seq, mount.status(*key)?)))
        .collect::<Test<_>>()?;
    assert!(
        matches!(
            statuses[..],
            [
                (5, InboxStatus::Admitted { .. }),
                (3, InboxStatus::Superseded { seen_seq: 5 }),
                (4, InboxStatus::Superseded { seen_seq: 5 }),
                (6, InboxStatus::Admitted { .. }),
                (2, InboxStatus::Superseded { seen_seq: 6 }),
            ]
        ),
        "{statuses:?}"
    );
    Ok(())
}

#[test]
fn an_undo_on_main_then_a_sender_retry_never_lands_the_delivery_again() -> Test {
    let w = World::new()?;
    let mount = w.billing(w.hmac(SECRET, None)?)?;
    let mut worker = w.worker(&mount)?;
    let body = paid(1, 1)?;
    let sent = signed(SECRET, "evt_1", w.seconds()?, &body)?;
    let key = mount.receive(&sent, &body)?.key;
    worker.drain_due()?;
    assert_eq!(w.payments()?, [(1, 1)]);
    let billing = w.home.session(w.people.billing)?;
    billing.history().undo(&billing.branch_head()?)?;
    assert_eq!(w.payments()?, [], "the undo took the payment back");
    assert_eq!(
        mount.receive(&sent, &body)?.status,
        InboxStatus::Deduplicated
    );
    worker.drain_due()?;
    assert_eq!(mount.admit(key)?, mount.status(key)?);
    assert!(matches!(mount.status(key)?, InboxStatus::Admitted { .. }));
    assert_eq!(w.payments()?, [], "the retry landed nothing");
    // The cursor survived the undo too: an older sequence stays stale.
    send(&w, &mount, 1, 1)?;
    worker.drain_due()?;
    assert_eq!(w.payments()?, []);
    Ok(())
}

#[test]
fn a_malformed_body_is_rejected_and_fails_its_admission_for_good() -> Test {
    let w = World::new()?;
    let mount = w.billing(w.hmac(SECRET, None)?)?;
    let mut worker = w.worker(&mount)?;
    let body = b"{\"not\": \"an invoice\"}".to_vec();
    let sent = signed(SECRET, "evt_bad", w.seconds()?, &body)?;
    let key = mount.receive(&sent, &body)?.key;
    let effects = &w.home;
    let owed = worth_query_ops::OpsHome::new(effects).due_effects(8)?;
    let admission = owed
        .iter()
        .find(|e| e.intent().destination == Billing::DESTINATION);
    let admission = admission.ok_or("the admission is owed")?.id();
    worker.drain_due()?;
    let rejected = InboxStatus::Rejected {
        reason: RejectReason::Malformed,
    };
    assert_eq!(mount.status(key)?, rejected);
    assert_eq!(w.payments()?, []);
    // Its admission effect failed for good: it is never sent again.
    assert_eq!(
        worth_query_ops::OpsHome::new(effects)
            .effect(admission)?
            .state(),
        EffectState::Failed
    );
    assert!(worth_query_ops::OpsHome::new(effects)
        .due_effects(8)?
        .is_empty());
    assert_eq!(mount.admit(key)?, rejected);
    Ok(())
}

#[test]
fn a_principal_without_its_rights_at_admission_is_rejected_and_lands_nothing() -> Test {
    let w = World::new()?;
    let mount = w.billing(w.hmac(SECRET, None)?)?;
    let key = send(&w, &mount, 1, 1)?;
    w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(super::webhook_world::SCOPE),
            worth_query_host::grant_named(b"billing"),
        )
    })?;
    w.worker(&mount)?.drain_due()?;
    let rejected = InboxStatus::Rejected {
        reason: RejectReason::Authority,
    };
    assert_eq!(mount.status(key)?, rejected);
    assert_eq!(w.payments()?, []);
    Ok(())
}

/// The billing provider again, reconciling stale events from itself.
pub struct Mirror;

impl WorthWebhook for Mirror {
    type Program = Shop;
    const PROVIDER: &'static str = "mirror";
    const DESTINATION: u64 = 0x5745_4203;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = BILLING;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::ReconcileFromProvider;
    type Event = InvoicePaid;
    type Admit = RecordMirror;

    fn action(delivery: WebhookDelivery) -> Self::Admit {
        RecordMirror { delivery }
    }

    fn version(event: &InvoicePaid) -> ExternalVersion {
        Billing::version(event)
    }

    fn admit(
        d: &mut worth_query_host::Draft<'_, Shop, RecordMirror>,
        event: &InvoicePaid,
    ) -> Result<(), Error> {
        record(d, event)
    }
}

#[test]
fn a_stale_delivery_under_reconcile_is_superseded_then_handed_to_the_hook() -> Test {
    let w = World::new()?;
    let stale = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&stale);
    let config = WebhookConfig::new(w.hmac(SECRET, None)?, w.people.billing);
    let missing = w
        .ingress
        .mount::<Mirror, _>(WebhookConfig::new(w.hmac(SECRET, None)?, w.people.billing));
    assert!(matches!(missing, Err(worth_jobs::Error::InvalidConfig)));
    let mount = w
        .ingress
        .mount_reconciling::<Mirror, _>(config, move |event, at| {
            seen.lock()
                .map(|mut s| s.push((event.seq, at)))
                .unwrap_or(())
        })?;
    let mut worker = mount
        .serve(worth_query_ops::HomeWorkerBuilder::new(&w.home))
        .build()?;
    for seq in [4, 2] {
        let body = paid(1, seq)?;
        mount.receive(
            &signed(SECRET, &format!("m{seq}"), w.seconds()?, &body)?,
            &body,
        )?;
        worker.drain_due()?;
    }
    assert_eq!(w.payments()?, [(1, 4)]);
    assert_eq!(*stale.lock().map_err(|_| "poisoned")?, [(2, 4)]);
    Ok(())
}
