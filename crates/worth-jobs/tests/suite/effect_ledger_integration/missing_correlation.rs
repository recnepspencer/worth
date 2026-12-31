//! An inbox entry stored without the field that says what it answers is
//! refused wherever it is read. It is never taken for a delivery that
//! answers nothing, which would acknowledge a reply no effect was
//! confirmed by.
use std::sync::{Arc, Mutex};

use worth_jobs::{
    Error, ExternalCursor, HybridWebhookVerifier, InboxStatus, OutboundSigner, OutboundWebhooks,
    WebhookAdmission, WebhookConfig, WebhookReply, WorthWebhookIngress,
};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, InlineBytes, RebacPolicy, Timestamp, Value,
    WorthRecord,
};
use worth_query_host::HomeId;
use worth_query_open::RamMedia;
use worth_query_ops::DriverOutcome;

use super::{emit_ack, emit_notice, signing_key};
use crate::suite::webhook_world::{
    config, Notify, Partner, PartnerAck, Payment, Payments, ShipmentNotice, Shop, Test, World,
};

/// `WebhookInbox` as stored before it said what a reply answers.
#[derive(Clone, Debug, WorthRecord)]
#[worth(name = "worth.jobs.webhook_inbox", key(inbox))]
struct EntryWithoutReply {
    inbox: InlineBytes<32>,
    provider: BoundedString<64>,
    received_at: Timestamp,
    body: InlineBytes<{ 1 << 20 }>,
    state: u64,
    seen_seq: u64,
    reason: u64,
    admitted_at: Option<Timestamp>,
    intake: Option<u64>,
}

worth_program! {
    struct ShopWithoutReply;
    name: "shop",
    version: 1,
    entities: [Payment],
    records: [EntryWithoutReply, ExternalCursor, WebhookReply],
    queries: [Payments],
    actions: [Notify],
    effects: [ShipmentNotice, PartnerAck],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn an_admitted_reply_stored_without_its_correlation_is_refused_never_acknowledged() -> Test {
    let (a, b) = (World::new()?, World::at(HomeId::from_bytes([63; 16]))?);
    let (key_a, key_b) = (signing_key(&a, "lost-a")?, signing_key(&b, "lost-b")?);
    let verifying = key_b.verifying_key().clone();
    let partner = a.people.partner;
    let mounted = |ingress: &WorthWebhookIngress<Shop>| {
        let config = WebhookConfig::new(HybridWebhookVerifier::new(verifying.clone()), partner);
        ingress.mount::<Partner, _>(config, WebhookAdmission::new(|_, _| Ok(())))
    };
    let replies = mounted(&a.ingress)?;
    let (tx, rx) = std::sync::mpsc::channel();
    let notices = OutboundWebhooks::new(&a.ingress, OutboundSigner::new(key_a));
    let mut worker = notices
        .serve::<ShipmentNotice>(
            worth_query_ops::HomeWorkerBuilder::new(&a.home),
            move |signed| {
                tx.send(signed).map_err(|_| Error::InvalidConfig)?;
                Ok(DriverOutcome::Uncertain)
            },
        )
        .build()?;
    emit_notice(&a, 1)?;
    worker.drain_due()?;
    let notice = rx.try_recv()?;
    let (tx, rx) = std::sync::mpsc::channel();
    let acks = OutboundWebhooks::new(&b.ingress, OutboundSigner::new(key_b));
    emit_ack(&b, notice.effect, notice.event)?;
    acks.serve::<PartnerAck>(
        worth_query_ops::HomeWorkerBuilder::new(&b.home),
        move |signed| {
            tx.send(signed).map_err(|_| Error::InvalidConfig)?;
            Ok(DriverOutcome::Accepted)
        },
    )
    .build()?
    .drain_due()?;
    let reply = rx.try_recv()?;
    let key = replies.receive(&reply.headers, &reply.body)?.key;
    assert!(matches!(replies.admit(key)?, InboxStatus::Admitted { .. }));

    let id = a.home.home_id();
    let (clock, disk) = (a.clock, a.disk);
    drop((worker, replies, notices, a.ingress));
    a.home.close()?;
    drop(a.home);
    let (old, _) = worth_query_open::HomeBuilder::<ShopWithoutReply>::new(
        RamMedia::new(&disk),
        config(id, &clock),
    )
    .open()?;
    let bytes = worth_value::RawBytes::try_new(key.to_bytes().to_vec())?;
    old.govern(|g| {
        let entry = g
            .record::<EntryWithoutReply>(&[Value::Bytes(bytes.clone())])?
            .ok_or("the admitted entry")?;
        Ok::<_, Box<dyn std::error::Error>>(g.put_record(entry)?)
    })?;
    old.close()?;
    drop(old);

    let (home, _) =
        worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(&disk), config(id, &clock))
            .open()?;
    let ingress = WorthWebhookIngress::open(home.clone())?;
    let replies = mounted(&ingress)?;
    for read in [replies.status(key), replies.admit(key)] {
        let refused =
            matches!(&read, Err(Error::Home(error)) if error.to_string().contains("reply"));
        assert!(refused, "{read:?}");
    }
    // Its owed delivery effect is retried and reported, never completed.
    let errors = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&errors);
    replies
        .serve(worth_query_ops::HomeWorkerBuilder::new(&home))
        .on_error(move |error| {
            if let Ok(mut seen) = seen.lock() {
                seen.push(error.to_string());
            }
        })
        .build()?
        .drain_due()?;
    let errors = errors.lock().map_err(|_| "errors")?;
    assert!(errors.iter().any(|e| e.contains("reply")), "{errors:?}");
    Ok(())
}
