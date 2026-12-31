//! Outbound webhooks: a shop's shipment notice leaves signed by ML-DSA-65
//! and Ed25519 (and, for a legacy receiver, HMAC-SHA256), a second Worth
//! home verifies and deduplicates it, that home's signed reply confirms
//! the notice's effect, and an environment fork sends nothing at all.
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use worth_jobs::{
    AdmissionMode, Error, ExternalVersion, HmacVerifier, HybridWebhookVerifier, InboxStatus,
    OutOfOrderPolicy, OutboundSigner, OutboundWebhooks, RejectReason, SealedSecret, SignedWebhook,
    StagingPolicy, WebhookAdmission, WebhookConfig, WorthWebhook, WorthWebhookIngress,
};
use worth_query_decl::lowering::{Declares, Effect, WorthEffect};
use worth_query_decl::{Ability, PurposeId, Rights};
use worth_query_host::{Grant, GrantTarget, HomeId, Run, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{DriverOutcome, EffectPosture, EffectState, HomeWorker};
use worth_sso::HybridSigningKey;

use super::webhook_world::{
    binding, config, Acknowledge, Notify, Partner, PartnerAck, ShipmentNotice, Shop, Test, World,
    PARTNER, SECRET,
};

impl ::worth_query_decl::__macro::WorthDeclaration for PartnerAck {
    type Kind = ::worth_query_decl::lowering::Effect;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Effect(
            ::worth_query_decl::lowering::EffectDecl::of::<Self>(),
        );
}
impl WorthEffect for PartnerAck {
    const DESTINATION: u64 = 0x5041_0001;
    const OPERATION: u64 = 1;
}

/// Shipment notices, as the partner's home receives them.
pub struct Notices;

impl WorthWebhook for Notices {
    const PROVIDER: &'static str = "shop-a";
    const DESTINATION: u64 = 0x5745_4204;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PARTNER;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = ShipmentNotice;
    type Admit = Acknowledge;

    fn version(event: &ShipmentNotice) -> ExternalVersion {
        ExternalVersion {
            subject: event.order.to_le_bytes().to_vec(),
            seq: 1,
        }
    }
}

fn key(w: &World, label: &'static str) -> Test<HybridSigningKey> {
    Ok(HybridSigningKey::create(&w.kms, binding(&w.scope, label))?.0)
}

/// Sends `message` from `w`'s home in a commit of its own.
fn emit<E: WorthEffect>(w: &World, message: &E) -> Test
where
    Shop: Declares<Effect, E>,
{
    let session = w.home.session(w.people.partner)?;
    session
        .try_act::<_, _, Error>(Run::fresh(w.people.partner, Notify {}), |d, _| {
            Ok(d.send(message)?)
        })?
        .executed()?;
    Ok(())
}

/// A worker posting `W` to a channel, every delivery accepted.
fn outbound<W: WorthEffect>(
    outbound: &OutboundWebhooks<Shop>,
    worker: worth_query_ops::HomeWorkerBuilder<'static, Shop>,
) -> (
    worth_query_ops::HomeWorkerBuilder<'static, Shop>,
    Receiver<SignedWebhook>,
)
where
    Shop: Declares<Effect, W>,
{
    let (sent, posted) = mpsc::channel();
    let worker = outbound.serve::<W>(worker, move |signed| {
        sent.send(signed).map_err(|_| Error::InvalidConfig)?;
        Ok(DriverOutcome::Accepted)
    });
    (worker, posted)
}

/// Runs `worker` through its wakes for up to an hour of home time, until
/// `done` holds.
fn pump(
    w: &World,
    worker: &mut HomeWorker<'static, Shop>,
    mut done: impl FnMut() -> Test<bool>,
) -> Test<bool> {
    for _ in 0..256 {
        worker.drain_due()?;
        if done()? {
            return Ok(true);
        }
        let now = u64::try_from(w.home.clock()?.unix_micros())?;
        let next = worker.next_wake().map_or(now + 60_000_000, |at| at.get());
        w.advance(Duration::from_micros(next.saturating_sub(now).max(1)))?;
        worker.wake();
    }
    Ok(false)
}

#[test]
fn a_signed_notice_verifies_at_a_worth_home_and_its_signed_reply_confirms_it() -> Test {
    let (a, b) = (World::new()?, World::at(HomeId::from_bytes([52; 16]))?);
    let (key_a, key_b) = (key(&a, "a")?, key(&b, "b")?);
    let (a_kid, b_verifier) = (key_a.verifying_key().clone(), key_b.verifying_key().clone());
    let legacy = HmacVerifier::seal(&a.kms, binding(&a.scope, "legacy"), SECRET)?;
    let sealed = SealedSecret {
        binding: binding(&a.scope, "legacy"),
        envelope: &legacy,
    };
    let signer = OutboundSigner::new(key_a).with_legacy_hmac(&a.kms, sealed)?;
    let notices = OutboundWebhooks::new(&a.ingress, signer);
    let replies = a.ingress.mount::<Partner, _>(
        WebhookConfig::new(HybridWebhookVerifier::new(b_verifier), a.people.partner),
        WebhookAdmission::new(|_, _| Ok(())),
    )?;
    let (worker, posted) =
        outbound::<ShipmentNotice>(&notices, worth_query_ops::HomeWorkerBuilder::new(&a.home));
    let mut a_worker = replies.serve(worker).build()?;
    emit(&a, &ShipmentNotice { order: 7 })?;
    a_worker.drain_due()?;
    let notice = posted.try_recv()?;
    assert_eq!(
        notice
            .headers
            .get("x-worth-timestamp")
            .ok_or("stamped")?
            .to_str()?,
        a.seconds()?.to_string()
    );

    // The partner's home verifies the hybrid signature over exact bytes.
    let admit = |_: &mut worth_query_host::Draft<'_, Shop, Acknowledge>, _: &ShipmentNotice| Ok(());
    let inbox = b.ingress.mount::<Notices, _>(
        WebhookConfig::new(HybridWebhookVerifier::new(a_kid), b.people.partner),
        WebhookAdmission::new(admit),
    )?;
    assert_eq!(
        inbox.receive(&notice.headers, &notice.body)?.status,
        InboxStatus::Accepted
    );
    assert_eq!(
        inbox.receive(&notice.headers, &notice.body)?.status,
        InboxStatus::Deduplicated
    );
    let mut tampered = notice.body.to_vec();
    *tampered.last_mut().ok_or("a body")? ^= 1;
    assert!(matches!(
        inbox.receive(&notice.headers, &tampered),
        Err(Error::WebhookRefused)
    ));
    // A legacy receiver checks the HMAC-SHA256 header alone.
    let legacy = b.ingress.mount::<Notices, _>(
        WebhookConfig::new(b.hmac(SECRET, None)?, b.people.partner),
        WebhookAdmission::new(admit),
    )?;
    assert_eq!(
        legacy.receive(&notice.headers, &notice.body)?.status,
        InboxStatus::Deduplicated
    );

    // Its signed reply lands at the shop and confirms the notice's effect.
    let acks = OutboundWebhooks::new(&b.ingress, OutboundSigner::new(key_b));
    let (b_worker, b_posted) =
        outbound::<PartnerAck>(&acks, worth_query_ops::HomeWorkerBuilder::new(&b.home));
    emit(
        &b,
        &PartnerAck {
            effect: notice.effect,
            event: notice.event,
        },
    )?;
    b_worker.build()?.drain_due()?;
    let reply = b_posted.try_recv()?;
    let receipt = replies.receive(&reply.headers, &reply.body)?;
    let confirmed = pump(&a, &mut a_worker, || {
        Ok(worth_query_ops::OpsHome::new(&a.home)
            .effect(notice.effect)?
            .state()
            .is_terminal())
    })?;
    assert!(confirmed, "the reply confirmed the notice");
    assert!(matches!(
        replies.status(receipt.key)?,
        InboxStatus::Admitted { .. }
    ));
    assert!(posted.try_recv().is_err(), "the notice was sent once");
    Ok(())
}

#[test]
fn a_reply_naming_an_event_the_home_never_sent_confirms_nothing() -> Test {
    let (a, b) = (World::new()?, World::at(HomeId::from_bytes([53; 16]))?);
    let (key_a, key_b) = (key(&a, "a")?, key(&b, "b")?);
    let notices = OutboundWebhooks::new(&a.ingress, OutboundSigner::new(key_a));
    let replies = a.ingress.mount::<Partner, _>(
        WebhookConfig::new(
            HybridWebhookVerifier::new(key_b.verifying_key().clone()),
            a.people.partner,
        ),
        WebhookAdmission::new(|_, _| Ok(())),
    )?;
    let (worker, posted) =
        outbound::<ShipmentNotice>(&notices, worth_query_ops::HomeWorkerBuilder::new(&a.home));
    let mut a_worker = replies.serve(worker).build()?;
    emit(&a, &ShipmentNotice { order: 7 })?;
    a_worker.drain_due()?;
    let notice = posted.try_recv()?;
    let acks = OutboundWebhooks::new(&b.ingress, OutboundSigner::new(key_b));
    let (b_worker, b_posted) =
        outbound::<PartnerAck>(&acks, worth_query_ops::HomeWorkerBuilder::new(&b.home));
    let mut forged = notice.event;
    *forged.first_mut().ok_or("an event id")? ^= 1;
    emit(
        &b,
        &PartnerAck {
            effect: notice.effect,
            event: forged,
        },
    )?;
    b_worker.build()?.drain_due()?;
    let reply = b_posted.try_recv()?;
    let key = replies.receive(&reply.headers, &reply.body)?.key;
    a_worker.drain_due()?;
    let refused = InboxStatus::Rejected {
        reason: RejectReason::UnknownCorrelation,
    };
    assert_eq!(replies.status(key)?, refused);
    assert!(!worth_query_ops::OpsHome::new(&a.home)
        .effect(notice.effect)?
        .state()
        .is_terminal());
    Ok(())
}

#[test]
fn a_reply_its_integration_principal_may_no_longer_admit_confirms_nothing() -> Test {
    let (a, b) = (World::new()?, World::at(HomeId::from_bytes([55; 16]))?);
    let (key_a, key_b) = (key(&a, "a")?, key(&b, "b")?);
    let notices = OutboundWebhooks::new(&a.ingress, OutboundSigner::new(key_a));
    let replies = a.ingress.mount::<Partner, _>(
        WebhookConfig::new(
            HybridWebhookVerifier::new(key_b.verifying_key().clone()),
            a.people.partner,
        ),
        WebhookAdmission::new(|_, _| Ok(())),
    )?;
    let (worker, posted) =
        outbound::<ShipmentNotice>(&notices, worth_query_ops::HomeWorkerBuilder::new(&a.home));
    let mut a_worker = replies.serve(worker).build()?;
    emit(&a, &ShipmentNotice { order: 7 })?;
    a_worker.drain_due()?;
    let notice = posted.try_recv()?;
    let acks = OutboundWebhooks::new(&b.ingress, OutboundSigner::new(key_b));
    let (b_worker, b_posted) =
        outbound::<PartnerAck>(&acks, worth_query_ops::HomeWorkerBuilder::new(&b.home));
    emit(
        &b,
        &PartnerAck {
            effect: notice.effect,
            event: notice.event,
        },
    )?;
    b_worker.build()?.drain_due()?;
    let reply = b_posted.try_recv()?;
    let key = replies.receive(&reply.headers, &reply.body)?.key;
    // The genuine reply arrives, but its admitting principal is gone.
    worth_query_ops::OpsHome::new(&a.home)
        .governance()
        .deactivate_principal(a.people.partner)?;
    a_worker.drain_due()?;
    let refused = InboxStatus::Rejected {
        reason: RejectReason::Authority,
    };
    assert_eq!(replies.status(key)?, refused);
    // No reply was recorded, so no status question ever confirms it.
    let confirmed = pump(&a, &mut a_worker, || {
        Ok(worth_query_ops::OpsHome::new(&a.home)
            .effect(notice.effect)?
            .state()
            == EffectState::Completed)
    })?;
    assert!(!confirmed, "an unadmitted reply confirmed the notice");
    Ok(())
}

#[test]
fn an_environment_fork_signs_and_sends_no_webhook() -> Test {
    let a = World::new()?;
    let disk = RamDisk::new();
    let (fork, _) = worth_query_ops::OpsHome::new(&a.home).environment_fork(
        RamMedia::new(&disk),
        config(HomeId::from_bytes([54; 16]), &a.clock),
    )?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&fork).effect_posture()?,
        EffectPosture::Inert
    );
    let forked = World {
        clock: a.clock.clone(),
        disk,
        ingress: WorthWebhookIngress::open(fork.clone())?,
        home: fork,
        people: a.people,
        kms: worth_query_open::LocalKmsProvider::from_master_key(worth_value::MasterKey::hybrid(
            [5; 32],
        )),
        scope: a.scope.clone(),
    };
    // The fork's operator holds the production key and serves notices.
    let notices = OutboundWebhooks::new(&forked.ingress, OutboundSigner::new(key(&a, "a")?));
    let (worker, posted) = outbound::<ShipmentNotice>(
        &notices,
        worth_query_ops::HomeWorkerBuilder::new(&forked.home),
    );
    let mut worker = worker.build()?;
    emit(&forked, &ShipmentNotice { order: 9 })?;
    pump(&forked, &mut worker, || Ok(false))?;
    assert!(posted.try_recv().is_err(), "an inert fork posts nothing");
    Ok(())
}

/// The partner's replies, quarantined on intakes of their own.
pub struct StagedReplies;

const REPLIES: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/replies",
    max_open_branches: 4,
    require_quorum: false,
};

impl WorthWebhook for StagedReplies {
    const PROVIDER: &'static str = "partner-staged";
    const DESTINATION: u64 = 0x5745_4205;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PARTNER;
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(REPLIES);
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = PartnerAck;
    type Admit = super::webhook_world::StageAcknowledge;

    fn version(event: &PartnerAck) -> ExternalVersion {
        Partner::version(event)
    }

    fn correlation(event: &PartnerAck) -> Option<worth_jobs::Correlation> {
        Partner::correlation(event)
    }
}

#[test]
fn a_quarantined_reply_still_confirms_the_notice_it_answers() -> Test {
    let (a, b) = (World::new()?, World::at(HomeId::from_bytes([55; 16]))?);
    let (key_a, key_b) = (key(&a, "a")?, key(&b, "b")?);
    let acker = a.home.govern(|tx| tx.set_principal(b"acker", true))?.0;
    let enter = Rights::of(&[Ability::Enter, Ability::Read]);
    let main = GrantTarget::Branch(MAIN);
    a.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"acker"),
            acker,
            enter,
            main,
        ))
    })?;
    let notices = OutboundWebhooks::new(&a.ingress, OutboundSigner::new(key_a));
    let replies = a.ingress.mount::<StagedReplies, _>(
        WebhookConfig::new(
            HybridWebhookVerifier::new(key_b.verifying_key().clone()),
            acker,
        ),
        WebhookAdmission::new(|_, _| Ok(())),
    )?;
    let (worker, posted) =
        outbound::<ShipmentNotice>(&notices, worth_query_ops::HomeWorkerBuilder::new(&a.home));
    let mut a_worker = replies.serve(worker).build()?;
    emit(&a, &ShipmentNotice { order: 7 })?;
    a_worker.drain_due()?;
    let notice = posted.try_recv()?;
    let acks = OutboundWebhooks::new(&b.ingress, OutboundSigner::new(key_b));
    let (b_worker, b_posted) =
        outbound::<PartnerAck>(&acks, worth_query_ops::HomeWorkerBuilder::new(&b.home));
    let ack = PartnerAck {
        effect: notice.effect,
        event: notice.event,
    };
    emit(&b, &ack)?;
    b_worker.build()?.drain_due()?;
    let reply = b_posted.try_recv()?;
    let receipt = replies.receive(&reply.headers, &reply.body)?;
    let effects = &a.home;
    let confirmed = pump(&a, &mut a_worker, || {
        Ok(worth_query_ops::OpsHome::new(effects)
            .effect(notice.effect)?
            .state()
            .is_terminal())
    })?;
    assert!(confirmed, "the quarantined reply confirmed the notice");
    let InboxStatus::Quarantined { branch_id } = replies.status(receipt.key)? else {
        return Err("the reply is quarantined".into());
    };
    let open = a.ingress.intakes().open_intakes(REPLIES)?;
    assert_eq!(
        open.iter().map(|(_, b)| *b).collect::<Vec<_>>(),
        [branch_id]
    );
    Ok(())
}
