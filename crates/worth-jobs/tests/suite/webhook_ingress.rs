//! Stage 1: a delivery is appended only when a signature it carries
//! verifies over its exact bytes and its send time lies within the replay
//! window of the home clock; a repeat appends nothing; and the ingress
//! principal is mounted only while it holds no grant outside the inbox.
use std::time::Duration;

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use worth_jobs::{
    Dedupe, Ed25519WebhookVerifier, Error, InboxStatus, WebhookAdmission, WebhookConfig,
};
use worth_query_decl::{Ability, Rights};
use worth_query_host::{Grant, GrantTarget, MAIN};

use super::webhook_world::{
    headers, paid, record, signed, Billing, Test, World, OLD_SECRET, SCOPE, SECRET,
};

#[test]
fn a_delivery_repeated_ten_times_is_appended_once_and_admitted_once() -> Test {
    let w = World::new()?;
    let mount = w.billing(w.hmac(SECRET, None)?)?;
    let body = paid(1, 1)?;
    let sent = signed(SECRET, "evt_1", w.seconds()?, &body)?;
    let first = mount.receive(&sent, &body)?;
    assert_eq!(first.status, InboxStatus::Accepted);
    for _ in 0..9 {
        let again = mount.receive(&sent, &body)?;
        assert_eq!(
            (again.key, again.status),
            (first.key, InboxStatus::Deduplicated)
        );
    }
    let mut worker = w.worker(&mount)?;
    worker.drain_due()?;
    assert_eq!(w.payments()?, [(1, 1)]);
    assert!(matches!(
        mount.status(first.key)?,
        InboxStatus::Admitted { .. }
    ));
    // A retry after admission is answered from the entry.
    assert_eq!(
        mount.receive(&sent, &body)?.status,
        InboxStatus::Deduplicated
    );
    worker.drain_due()?;
    assert_eq!(w.payments()?, [(1, 1)]);
    Ok(())
}

#[test]
fn a_one_bit_tamper_of_the_signature_body_or_headers_appends_nothing() -> Test {
    let w = World::new()?;
    let mount = w.billing(w.hmac(SECRET, None)?)?;
    let body = paid(1, 1)?;
    let now = w.seconds()?;
    let sent = signed(SECRET, "evt_1", now, &body)?;
    let tag = sent.get("webhook-signature").ok_or("signed")?.to_str()?;
    let mut bits = STANDARD.decode(tag.trim_start_matches("v1,"))?;
    *bits.first_mut().ok_or("a tag")? ^= 1;
    let flipped = headers("evt_1", now, &format!("v1,{}", STANDARD.encode(&bits)))?;
    let mut tampered = body.clone();
    *tampered.last_mut().ok_or("a body")? ^= 1;
    let attempts = [
        (flipped, body.clone()),
        (sent.clone(), tampered),
        (
            signed(SECRET, "evt_2", now, &body)?.tap_id("evt_1")?,
            body.clone(),
        ),
        (
            signed(SECRET, "evt_1", now, &body)?.tap_stamp(now + 1)?,
            body.clone(),
        ),
        (headers("evt_1", now, "v1,not base64!")?, body.clone()),
        (headers("evt.1", now, "v1,AAAA")?, body.clone()),
        (
            signed(b"whsec-unknown-0123456789", "evt_1", now, &body)?,
            body.clone(),
        ),
    ];
    for (headers, body) in attempts {
        assert!(matches!(
            mount.receive(&headers, &body),
            Err(Error::WebhookRefused)
        ));
    }
    let mut missing = sent.clone();
    missing.remove("webhook-timestamp");
    assert!(matches!(
        mount.receive(&missing, &body),
        Err(Error::WebhookRefused)
    ));
    assert_eq!(mount.receive(&sent, &body)?.status, InboxStatus::Accepted);
    Ok(())
}

/// Rewrites one header of a signed delivery, keeping its signature.
trait Retag: Sized {
    fn tap_id(self, id: &str) -> Test<Self>;
    fn tap_stamp(self, seconds: u64) -> Test<Self>;
}

impl Retag for http::HeaderMap {
    fn tap_id(mut self, id: &str) -> Test<Self> {
        self.insert("webhook-id", id.parse()?);
        Ok(self)
    }

    fn tap_stamp(mut self, seconds: u64) -> Test<Self> {
        self.insert("webhook-timestamp", seconds.to_string().parse()?);
        Ok(self)
    }
}

#[test]
fn a_send_time_beyond_the_replay_window_either_way_is_refused() -> Test {
    let w = World::new()?;
    let mount = w.billing(w.hmac(SECRET, None)?)?;
    let now = w.seconds()?;
    for (id, at, admitted) in [
        ("stale", now - 301, false),
        ("ahead", now + 301, false),
        ("oldest", now - 300, true),
        ("latest", now + 300, true),
    ] {
        let body = paid(1, at)?;
        let received = mount.receive(&signed(SECRET, id, at, &body)?, &body);
        match admitted {
            true => assert_eq!(received?.status, InboxStatus::Accepted),
            false => assert!(
                matches!(received, Err(Error::DeliveryOutsideWindow)),
                "{id}"
            ),
        }
    }
    // The window moves with the home clock, never the host's.
    let body = paid(2, 1)?;
    let early = signed(SECRET, "early", now, &body)?;
    w.advance(Duration::from_secs(301))?;
    assert!(matches!(
        mount.receive(&early, &body),
        Err(Error::DeliveryOutsideWindow)
    ));
    Ok(())
}

#[test]
fn a_secret_rotated_mid_stream_drops_no_delivery() -> Test {
    let w = World::new()?;
    let rotating = w.billing(w.hmac(SECRET, Some(OLD_SECRET))?)?;
    let now = w.seconds()?;
    let mut worker = w.worker(&rotating)?;
    for (seq, secret) in [
        (1, OLD_SECRET),
        (2, OLD_SECRET),
        (3, SECRET),
        (4, OLD_SECRET),
        (5, SECRET),
    ] {
        let body = paid(1, seq)?;
        let sent = signed(secret, &format!("evt_{seq}"), now, &body)?;
        assert_eq!(
            rotating.receive(&sent, &body)?.status,
            InboxStatus::Accepted
        );
        worker.drain_due()?;
    }
    assert_eq!(w.payments()?, [(1, 1), (1, 2), (1, 3), (1, 4), (1, 5)]);
    // Once the previous secret is retired it verifies nothing.
    let retired = w.billing(w.hmac(SECRET, None)?)?;
    let body = paid(1, 6)?;
    let late = signed(OLD_SECRET, "evt_6", now, &body)?;
    assert!(matches!(
        retired.receive(&late, &body),
        Err(Error::WebhookRefused)
    ));
    Ok(())
}

#[test]
fn an_ed25519_provider_rotates_keys_and_refuses_a_forged_or_hmac_signature() -> Test {
    let w = World::new()?;
    let current = Ed25519KeyPair::from_seed_unchecked(&[3; 32])?;
    let previous = Ed25519KeyPair::from_seed_unchecked(&[4; 32])?;
    let verifier = Ed25519WebhookVerifier::new(
        current.public_key().as_ref(),
        Some(previous.public_key().as_ref()),
    )?;
    let mount = w.billing(verifier)?;
    let now = w.seconds()?;
    let sign = |key: &Ed25519KeyPair, id: &str, body: &[u8]| -> Test<http::HeaderMap> {
        let content = [format!("{id}.{now}.").as_bytes(), body].concat();
        let signature = STANDARD.encode(key.sign(&content).as_ref());
        headers(id, now, &format!("v1a,{signature}"))
    };
    let (one, two) = (paid(1, 1)?, paid(1, 2)?);
    assert_eq!(
        mount.receive(&sign(&current, "a", &one)?, &one)?.status,
        InboxStatus::Accepted
    );
    assert_eq!(
        mount.receive(&sign(&previous, "b", &two)?, &two)?.status,
        InboxStatus::Accepted
    );
    let stranger = Ed25519KeyPair::from_seed_unchecked(&[9; 32])?;
    let three = paid(1, 3)?;
    assert!(matches!(
        mount.receive(&sign(&stranger, "c", &three)?, &three),
        Err(Error::WebhookRefused)
    ));
    let hmac = signed(SECRET, "c", now, &three)?;
    assert!(matches!(
        mount.receive(&hmac, &three),
        Err(Error::WebhookRefused)
    ));
    Ok(())
}

#[test]
fn a_provider_without_event_ids_deduplicates_by_content_when_it_opts_in() -> Test {
    let w = World::new()?;
    let mut config = WebhookConfig::new(w.hmac(SECRET, None)?, w.people.billing);
    config.dedupe = Dedupe::ContentHash;
    let mount = w
        .ingress
        .mount::<Billing, _>(config, WebhookAdmission::new(record))?;
    let now = w.seconds()?;
    let body = paid(1, 1)?;
    let mut sent = signed(SECRET, "", now, &body)?;
    sent.remove("webhook-id");
    assert_eq!(mount.receive(&sent, &body)?.status, InboxStatus::Accepted);
    assert_eq!(
        mount.receive(&sent, &body)?.status,
        InboxStatus::Deduplicated
    );
    let other = paid(1, 2)?;
    let mut next = signed(SECRET, "", now, &other)?;
    next.remove("webhook-id");
    assert_eq!(mount.receive(&next, &other)?.status, InboxStatus::Accepted);
    // Event-id dedupe refuses a delivery that names no event.
    let by_id = w.billing(w.hmac(SECRET, None)?)?;
    assert!(matches!(
        by_id.receive(&sent, &body),
        Err(Error::WebhookRefused)
    ));
    Ok(())
}

#[test]
fn an_over_privileged_ingress_principal_mounts_nothing() -> Test {
    let w = World::new()?;
    let ingress = w.ingress.principal();
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    let excess = [
        Grant::allow(
            worth_query_host::grant_named(b"leak@scope"),
            ingress,
            rows,
            GrantTarget::Scope(SCOPE),
        ),
        Grant::allow(
            worth_query_host::grant_named(b"worth.jobs.webhook.ingress"),
            ingress,
            Rights::of(&[
                Ability::Enter,
                Ability::Commit,
                Ability::Read,
                Ability::Write,
                Ability::Merge,
            ]),
            GrantTarget::Branch(MAIN),
        ),
        Grant::allow(
            worth_query_host::grant_named(b"leak@main"),
            ingress,
            rows,
            GrantTarget::Branch(MAIN),
        ),
    ];
    w.billing(w.hmac(SECRET, None)?)?;
    for grant in excess {
        w.home.govern(|tx| tx.grant(&grant))?;
        assert!(over_privileged(&w)?);
        // Reopening the ingress restores its own grant, never removes another.
        w.home.govern(|tx| tx.revoke(grant.target(), grant.id()))?;
        worth_jobs::WorthWebhookIngress::open(w.home.clone())?;
    }
    w.billing(w.hmac(SECRET, None)?)?;
    let fork = Rights::of(&[Ability::Fork]);
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"billing@fork"),
            w.people.billing,
            fork,
            GrantTarget::Branch(MAIN),
        ))
    })?;
    let session = w.home.session(w.people.billing)?;
    let side = session.branches().create("side")?;
    // A fork inherits the ingress's own grant, which is no excess.
    assert!(!over_privileged(&w)?, "a fork's inherited grant refused");
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"leak@side"),
            ingress,
            rows,
            GrantTarget::Branch(side),
        ))
    })?;
    assert!(over_privileged(&w)?);
    Ok(())
}

#[test]
fn a_grant_reaching_the_ingress_through_a_group_mounts_nothing() -> Test {
    let w = World::new()?;
    let ops = w.home.govern(|tx| tx.set_principal(b"ops", true))?.0;
    w.home
        .govern(|tx| tx.set_member(w.ingress.principal(), ops, true))?;
    // Membership alone widens nothing.
    assert!(!over_privileged(&w)?);
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    let inherited = [
        Grant::allow(
            worth_query_host::grant_named(b"ops@scope"),
            ops,
            rows,
            GrantTarget::Scope(SCOPE),
        ),
        Grant::allow(
            worth_query_host::grant_named(b"ops@entity"),
            ops,
            rows,
            GrantTarget::Entity(w.people.reader),
        ),
        Grant::allow(
            worth_query_host::grant_named(b"ops@main"),
            ops,
            Rights::of(&[Ability::Enter]),
            GrantTarget::Branch(MAIN),
        ),
    ];
    for grant in inherited {
        w.home.govern(|tx| tx.grant(&grant))?;
        assert!(over_privileged(&w)?, "{grant:?} reached the ingress");
        w.home.govern(|tx| tx.revoke(grant.target(), grant.id()))?;
        assert!(!over_privileged(&w)?);
    }
    Ok(())
}

/// Whether mounting the billing provider is refused as over-privileged.
fn over_privileged(w: &World) -> Test<bool> {
    let config = WebhookConfig::new(w.hmac(SECRET, None)?, w.people.billing);
    let mounted = w
        .ingress
        .mount::<Billing, _>(config, WebhookAdmission::new(record));
    Ok(matches!(mounted, Err(Error::IngressOverPrivileged)))
}

#[test]
fn a_mount_admitting_as_the_ingress_or_with_a_stray_reconcile_hook_is_refused() -> Test {
    let w = World::new()?;
    let as_ingress = WebhookConfig::new(w.hmac(SECRET, None)?, w.ingress.principal());
    let refused = w
        .ingress
        .mount::<Billing, _>(as_ingress, WebhookAdmission::new(record));
    assert!(matches!(refused, Err(Error::InvalidConfig)));
    let config = WebhookConfig::new(w.hmac(SECRET, None)?, w.people.billing);
    let stray = WebhookAdmission::new(record).reconcile_stale(|_, _| {});
    assert!(matches!(
        w.ingress.mount::<Billing, _>(config, stray),
        Err(Error::InvalidConfig)
    ));
    let mut oversized = WebhookConfig::new(w.hmac(SECRET, None)?, w.people.billing);
    oversized.max_body_bytes = worth_jobs::MAX_WEBHOOK_BODY + 1;
    let refused = w
        .ingress
        .mount::<Billing, _>(oversized, WebhookAdmission::new(record));
    assert!(matches!(refused, Err(Error::InvalidConfig)));
    Ok(())
}
