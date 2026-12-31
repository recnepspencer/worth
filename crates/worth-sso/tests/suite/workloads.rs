//! Workload identities: registered with a public credential only, issued
//! tokens by RFC 7523 client credentials at `/oauth/token`, each client
//! assertion accepted once, revoked for good, and delegated to by users
//! without gaining their rights.
use super::{fixture::*, oidc_client::member, passkey_device::ORIGIN, sso_world::*};
use http::{header::AUTHORIZATION, HeaderMap, HeaderValue};
use std::time::Duration;
use worth_query_decl::{PurposeId, Timestamp};
use worth_query_host::PrincipalStatus;
use worth_sso::*;

pub const WORKER: &str = "indexer";
pub const PURPOSE: PurposeId = PurposeId::new(7);
pub const WORKLOAD_TTL: Duration = Duration::from_secs(60);

/// A hybrid key of the workload's own, sealed under fresh custody.
pub fn workload_key() -> Test<HybridSigningKey> {
    let custody = Custody::new()?;
    Ok(HybridSigningKey::create(&custody, custody.binding())?.0)
}

pub fn spec(name: &str, credential: impl Into<WorkloadCredential>) -> Test<WorkloadSpec> {
    let kind = WorkloadKind::Worker;
    Ok(WorkloadSpec::new(
        name,
        kind,
        credential,
        PURPOSE,
        AUDIENCE,
        WORKLOAD_TTL,
    )?)
}

/// An assertion `key` signs as `name` for the token endpoint, alive a
/// minute from `now`.
pub fn assertion(key: &HybridSigningKey, name: &str, jti: u8, now: Timestamp) -> Test<String> {
    let exp = Timestamp::from_unix_micros(now.unix_micros() + 60_000_000);
    let endpoint = format!("{ORIGIN}/oauth/token");
    Ok(key.client_assertion(name, &endpoint, [jti; 16], exp)?)
}

/// `client_credentials` with `assertion` and any `extra` parameters.
pub fn exchange(w: &World, assertion: &str, extra: &str) -> Test<Reply> {
    let body = format!(
        "grant_type=client_credentials&client_assertion_type=urn%3Aietf%3Aparams%3Aoauth%3Aclient-assertion-type%3Ajwt-bearer&client_assertion={assertion}{extra}"
    );
    w.form("/oauth/token", &body)
}

/// The access token a successful exchange answers.
pub fn access(reply: &Reply) -> Test<String> {
    assert_eq!(reply.status, 200, "{}", reply.text()?);
    Ok(member(reply.text()?, "access_token")
        .ok_or("no token")?
        .to_owned())
}

pub fn bearer(token: &str) -> Test<HeaderMap> {
    let mut headers = HeaderMap::new();
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {token}"))?,
    );
    Ok(headers)
}

/// A world with workload [`WORKER`] registered under a key of its own.
fn registered() -> Test<(World, HybridSigningKey)> {
    let w = World::open()?;
    let key = workload_key()?;
    w.sso
        .identity()
        .register_workload(spec(WORKER, key.verifying_key().clone())?)?;
    Ok((w, key))
}

fn now(w: &World) -> Test<Timestamp> {
    Ok(w.app.clock()?)
}

#[test]
fn a_workload_spec_holds_a_name_audience_and_lifetime_in_range() -> Test {
    let key = workload_key()?.verifying_key().clone();
    let try_spec = |name: &str, audience: &str, ttl: Duration| {
        WorkloadSpec::new(
            name,
            WorkloadKind::Plugin,
            key.clone(),
            PURPOSE,
            audience,
            ttl,
        )
    };
    let long = "a".repeat(65);
    let refused = [
        ("indexer", AUDIENCE, Duration::ZERO),
        (
            "indexer",
            AUDIENCE,
            MAX_ACCESS_TTL + Duration::from_micros(1),
        ),
        ("", AUDIENCE, WORKLOAD_TTL),
        ("Indexer", AUDIENCE, WORKLOAD_TTL),
        ("index er", AUDIENCE, WORKLOAD_TTL),
        (long.as_str(), AUDIENCE, WORKLOAD_TTL),
        ("indexer", "", WORKLOAD_TTL),
    ];
    for (name, audience, ttl) in refused {
        assert_refused!(try_spec(name, audience, ttl), Error::WorkloadRefused, name);
    }
    try_spec(&"a".repeat(64), AUDIENCE, MAX_ACCESS_TTL)?;
    try_spec("svc.ingest-2_b", AUDIENCE, Duration::from_micros(1))?;
    Ok(())
}

#[test]
fn a_name_and_a_certificate_register_once_even_after_revocation() -> Test {
    let Idp { idp, home, .. } = Idp::new()?;
    let key = || -> Test<HybridVerifyingKey> { Ok(workload_key()?.verifying_key().clone()) };
    idp.register_workload(spec(WORKER, key()?)?)?;
    assert_refused!(
        idp.register_workload(spec(WORKER, key()?)?),
        Error::WorkloadRefused
    );
    idp.revoke_workload(WORKER)?;
    assert_refused!(
        idp.register_workload(spec(WORKER, key()?)?),
        Error::WorkloadRefused
    );
    let (_, standing) = worth_query_ops::OpsHome::new(&home)
        .governance()
        .find_principal(b"worth:workload:indexer")?;
    assert_eq!(standing, PrincipalStatus::Suspended);

    let print = CertFingerprint::of(b"leaf certificate");
    let made = idp.register_workload(spec("ingress", print)?)?;
    assert_eq!(&*made.principal_key, b"worth:workload:ingress");
    assert_eq!(made.purpose, PURPOSE);
    assert_refused!(
        idp.register_workload(spec("ingress-2", print)?),
        Error::WorkloadRefused
    );
    Ok(())
}

#[test]
fn enrolling_again_answers_the_same_registration_and_nothing_else() -> Test {
    let Idp { idp, .. } = Idp::new()?;
    let key = workload_key()?.verifying_key().clone();
    let first = idp.enroll_workload(spec(WORKER, key.clone())?)?;
    let again = idp.enroll_workload(spec(WORKER, key.clone())?)?;
    assert_eq!(
        (first.principal, &first.principal_key),
        (again.principal, &again.principal_key)
    );
    // Another key, purpose or kind under the name is refused.
    let other = workload_key()?.verifying_key().clone();
    assert_refused!(
        idp.enroll_workload(spec(WORKER, other)?),
        Error::WorkloadRefused
    );
    let purpose = WorkloadSpec::new(
        WORKER,
        WorkloadKind::Worker,
        key.clone(),
        PurposeId::new(8),
        AUDIENCE,
        WORKLOAD_TTL,
    )?;
    assert_refused!(idp.enroll_workload(purpose), Error::WorkloadRefused);
    let kind = WorkloadSpec::new(
        WORKER,
        WorkloadKind::Plugin,
        key.clone(),
        PURPOSE,
        AUDIENCE,
        WORKLOAD_TTL,
    )?;
    assert_refused!(idp.enroll_workload(kind), Error::WorkloadRefused);
    // A registration still refuses a taken name; a revoked one is never adopted.
    assert_refused!(
        idp.register_workload(spec(WORKER, key.clone())?),
        Error::WorkloadRefused
    );
    idp.revoke_workload(WORKER)?;
    assert_refused!(
        idp.enroll_workload(spec(WORKER, key)?),
        Error::WorkloadRevoked
    );
    Ok(())
}

#[test]
fn client_credentials_mints_a_token_of_the_workload_its_purpose_and_lifetime() -> Test {
    let (w, key) = registered()?;
    let at = now(&w)?;
    let reply = exchange(&w, &assertion(&key, WORKER, 1, at)?, "&client_id=indexer")?;
    let token = access(&reply)?;
    assert_eq!(member(reply.text()?, "token_type"), Some("Bearer"));
    assert!(
        reply.text()?.contains("\"expires_in\":60"),
        "{}",
        reply.text()?
    );
    let claims = w
        .sso
        .identity()
        .verifier(TokenPolicy::HybridPqOnly, AUDIENCE)
        .verify(&token, at)?;
    assert_eq!(&*claims.principal_key, b"worth:workload:indexer");
    assert_eq!(claims.purpose, Some(PURPOSE));
    assert_eq!(
        claims.expires_at.unix_micros(),
        at.unix_micros() + 60_000_000
    );
    let workload = claims.workload.ok_or("a workload token")?;
    assert_eq!(&*workload.workload_id, WORKER);
    assert!(workload.on_behalf_of.is_none());
    let caller = w.sso.authenticator().verify(&bearer(&token)?, at)?;
    assert_eq!(caller.session_id, Some(claims.session_id));
    Ok(())
}

#[test]
fn a_client_assertion_is_accepted_once() -> Test {
    let (w, key) = registered()?;
    let first = assertion(&key, WORKER, 1, now(&w)?)?;
    access(&exchange(&w, &first, "")?)?;
    assert_eq!(exchange(&w, &first, "")?.status, 400);
    // The same jti, signed again, is the same assertion.
    assert_eq!(
        exchange(&w, &assertion(&key, WORKER, 1, now(&w)?)?, "")?.status,
        400
    );
    access(&exchange(&w, &assertion(&key, WORKER, 2, now(&w)?)?, "")?)?;
    Ok(())
}

#[test]
fn a_refused_assertion_spends_nothing() -> Test {
    let (w, key) = registered()?;
    let at = now(&w)?;
    let endpoint = format!("{ORIGIN}/oauth/token");
    let late = |micros: i64| Timestamp::from_unix_micros(at.unix_micros() + micros);
    let foreign = workload_key()?;
    let good = assertion(&key, WORKER, 1, at)?;
    let (head, signature) = good.rsplit_once('.').ok_or("three segments")?;
    let mut tampered = Vec::new();
    for at_byte in [0, 3308, 3309, 3372] {
        let mut bytes = base64_decode(signature)?;
        *bytes.get_mut(at_byte).ok_or("in the signature")? ^= 1;
        tampered.push(format!("{head}.{}", base64_encode(&bytes)));
    }
    let mut refused = vec![
        key.client_assertion(
            WORKER,
            "https://elsewhere.example.com/oauth/token",
            [1; 16],
            late(60_000_000),
        )?,
        key.client_assertion(WORKER, &endpoint, [1; 16], at)?,
        key.client_assertion(WORKER, &endpoint, [1; 16], late(300_000_001))?,
        foreign.client_assertion(WORKER, &endpoint, [1; 16], late(60_000_000))?,
        key.client_assertion("crawler", &endpoint, [1; 16], late(60_000_000))?,
    ];
    refused.extend(tampered);
    for (n, presented) in refused.iter().enumerate() {
        assert_eq!(exchange(&w, presented, "")?.status, 400, "assertion {n}");
    }
    assert_eq!(exchange(&w, &good, "&client_id=crawler")?.status, 400);
    assert_eq!(exchange(&w, &good, "&on_behalf_of=00")?.status, 400);
    access(&exchange(&w, &good, "")?)?;
    Ok(())
}

#[test]
fn revoking_a_workload_ends_its_tokens_and_refuses_new_ones() -> Test {
    let (w, key) = registered()?;
    let idp = w.sso.identity();
    let token = access(&exchange(&w, &assertion(&key, WORKER, 1, now(&w)?)?, "")?)?;
    let epoch = idp.revocation_epoch()?;
    idp.revoke_workload(WORKER)?;
    assert_eq!(idp.revocation_epoch()?, epoch + 1);
    assert_refused!(
        w.sso.authenticator().verify(&bearer(&token)?, now(&w)?),
        Error::FamilyRevoked
    );
    assert_eq!(
        exchange(&w, &assertion(&key, WORKER, 2, now(&w)?)?, "")?.status,
        400
    );
    idp.revoke_workload(WORKER)?;
    assert_eq!(idp.revocation_epoch()?, epoch + 1);
    assert_eq!(idp.workload_for_certificate(b"no such leaf"), None);
    Ok(())
}

#[test]
fn a_workload_holding_only_a_certificate_has_no_client_credentials() -> Test {
    let w = World::open()?;
    let print = CertFingerprint::of(b"leaf certificate");
    w.sso.identity().register_workload(spec(WORKER, print)?)?;
    let key = workload_key()?;
    assert_eq!(
        exchange(&w, &assertion(&key, WORKER, 1, now(&w)?)?, "")?.status,
        400
    );
    Ok(())
}

fn base64_decode(text: &str) -> Test<Vec<u8>> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    Ok(URL_SAFE_NO_PAD.decode(text)?)
}

fn base64_encode(bytes: &[u8]) -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    URL_SAFE_NO_PAD.encode(bytes)
}
