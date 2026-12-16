//! Each verifier's keys and the boundary's limits: a hybrid verifier keeps
//! only its latest previous key, HMAC-SHA384 keys only SHA-384 tags, a
//! secret shorter than 16 bytes is refused however it was sealed, a
//! repeated header or a fifth signature refuses the delivery, and a
//! subject's first sequence may be zero.
use aws_lc_rs::hmac;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use http::{HeaderMap, HeaderName, HeaderValue};
use worth_jobs::{Error, HmacAlg, HmacVerifier, HybridWebhookVerifier, InboxStatus, SealedSecret};
use worth_sso::HybridSigningKey;
use worth_value::{seal_secret, SecretInput};

use super::webhook_world::{binding, headers, paid, signed, Test, World, SECRET};

const DOMAIN: &[u8] = b"worth.jobs.webhook.v1\0";

/// The Worth headers of event `id` sent at `seconds` over `body`, signed
/// by `key`.
fn hybrid(key: &HybridSigningKey, id: &str, seconds: u64, body: &[u8]) -> Test<HeaderMap> {
    let content = [format!("{id}.{seconds}.").as_bytes(), body].concat();
    let sig = STANDARD.encode(key.sign_in_domain(DOMAIN, &content)?);
    let kid = key.key_id();
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("x-worth-event-id", id.to_owned()),
        ("x-worth-timestamp", seconds.to_string()),
        ("x-worth-signature", format!("v1,kid={kid},sig={sig}")),
    ] {
        headers.insert(HeaderName::from_static(name), HeaderValue::try_from(value)?);
    }
    Ok(headers)
}

#[test]
fn a_hybrid_verifier_keeps_only_its_latest_previous_key() -> Test {
    let w = World::new()?;
    let key = |label| -> Test<HybridSigningKey> {
        Ok(HybridSigningKey::create(&w.kms, binding(&w.scope, label))?.0)
    };
    let (one, two, three) = (key("one")?, key("two")?, key("three")?);
    let verifier = HybridWebhookVerifier::new(three.verifying_key().clone())
        .with_previous(one.verifying_key().clone())
        .with_previous(two.verifying_key().clone());
    let mount = w.billing(verifier)?;
    let now = w.seconds()?;
    let body = paid(1, 1)?;
    for (signer, id) in [(&three, "current"), (&two, "previous")] {
        let sent = hybrid(signer, id, now, &body)?;
        assert_eq!(mount.receive(&sent, &body)?.status, InboxStatus::Accepted);
    }
    let retired = hybrid(&one, "retired", now, &body)?;
    assert!(matches!(
        mount.receive(&retired, &body),
        Err(Error::WebhookRefused)
    ));
    Ok(())
}

#[test]
fn an_hmac_sha384_verifier_admits_only_sha384_tags() -> Test {
    let w = World::new()?;
    let envelope = HmacVerifier::seal(&w.kms, binding(&w.scope, "sha384"), SECRET)?;
    let sealed = SealedSecret {
        binding: binding(&w.scope, "sha384"),
        envelope: &envelope,
    };
    let mount = w.billing(HmacVerifier::open(HmacAlg::Sha384, &w.kms, sealed, None)?)?;
    let (now, body) = (w.seconds()?, paid(1, 1)?);
    let content = [format!("evt.{now}.").as_bytes(), &body[..]].concat();
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA384, SECRET), &content);
    let sent = headers("evt", now, &format!("v1,{}", STANDARD.encode(tag.as_ref())))?;
    assert_eq!(mount.receive(&sent, &body)?.status, InboxStatus::Accepted);
    let sha256 = signed(SECRET, "evt2", now, &body)?;
    assert!(matches!(
        mount.receive(&sha256, &body),
        Err(Error::WebhookRefused)
    ));
    Ok(())
}

#[test]
fn a_secret_shorter_than_sixteen_bytes_is_refused_at_seal_and_at_open() -> Test {
    let w = World::new()?;
    let short = b"fifteen-bytes!!";
    assert!(matches!(
        HmacVerifier::seal(&w.kms, binding(&w.scope, "short"), short),
        Err(Error::InvalidConfig)
    ));
    // Sealed around the verifier, it is refused when opened, as either key.
    let envelope = seal_secret(
        &w.kms,
        binding(&w.scope, "short"),
        &SecretInput::new(&short.to_vec())?,
    )?;
    let sealed = SealedSecret {
        binding: binding(&w.scope, "short"),
        envelope: &envelope,
    };
    let good = HmacVerifier::seal(&w.kms, binding(&w.scope, "good"), SECRET)?;
    let current = SealedSecret {
        binding: binding(&w.scope, "good"),
        envelope: &good,
    };
    for (current, previous) in [(sealed, None), (current, Some(sealed))] {
        assert!(matches!(
            HmacVerifier::open(HmacAlg::Sha256, &w.kms, current, previous),
            Err(Error::InvalidConfig)
        ));
    }
    Ok(())
}

#[test]
fn a_repeated_header_or_a_fifth_signature_refuses_the_delivery() -> Test {
    let w = World::new()?;
    let mount = w.billing(w.hmac(SECRET, None)?)?;
    let (now, body) = (w.seconds()?, paid(1, 1)?);
    let sent = signed(SECRET, "evt", now, &body)?;
    for name in ["webhook-id", "webhook-timestamp", "webhook-signature"] {
        let mut repeated = sent.clone();
        let value = repeated.get(name).ok_or("a header")?.clone();
        repeated.append(HeaderName::from_static(name), value);
        assert!(
            matches!(mount.receive(&repeated, &body), Err(Error::WebhookRefused)),
            "{name} twice"
        );
    }
    let genuine = sent
        .get("webhook-signature")
        .ok_or("a signature")?
        .to_str()?;
    let many = |count: usize| headers("evt", now, &vec![genuine; count].join(" "));
    assert!(matches!(
        mount.receive(&many(5)?, &body),
        Err(Error::WebhookRefused)
    ));
    assert_eq!(
        mount.receive(&many(4)?, &body)?.status,
        InboxStatus::Accepted
    );
    Ok(())
}

#[test]
fn a_subjects_first_sequence_may_be_zero_and_supersedes_its_repeat() -> Test {
    let w = World::new()?;
    let mount = w.billing(w.hmac(SECRET, None)?)?;
    let body = paid(1, 0)?;
    let first = mount.receive(&signed(SECRET, "zero", w.seconds()?, &body)?, &body)?;
    assert!(matches!(
        mount.admit(first.key)?,
        InboxStatus::Admitted { .. }
    ));
    assert_eq!(w.payments()?, [(1, 0)]);
    let again = mount.receive(&signed(SECRET, "zero2", w.seconds()?, &body)?, &body)?;
    assert_eq!(
        mount.admit(again.key)?,
        InboxStatus::Superseded { seen_seq: 0 }
    );
    assert_eq!(w.payments()?, [(1, 0)]);
    Ok(())
}
