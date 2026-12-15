//! S8 non-interference of refusals: twin worlds that differ only in a
//! secret fact (whether a subject exists, is suspended, holds the
//! credential presented or answers in time, whether a client is
//! registered) answer every refused request with the same bytes.
use super::{fixture::*, oidc_client::*, passkey_device::*, sso_world::*};
use std::time::Duration;
use worth_query_decl::BoundedString;

/// The fact a world keeps from its callers.
#[derive(Clone, Copy, Debug)]
enum Secret {
    Unknown,
    Suspended,
    WrongKey,
    Lapsed,
}

/// The refused sign-in of a world where subject 1's passkey meets `secret`.
fn passkey_refusal(secret: Secret) -> Test<Vec<u8>> {
    let w = World::open()?;
    let mut device = Device::ed25519(1)?;
    if !matches!(secret, Secret::Unknown) {
        let cookie = w.recover(1)?;
        assert_eq!(w.enroll(&cookie, &device)?.status, 204);
    }
    if matches!(secret, Secret::Suspended) {
        w.sso.identity().deactivate_subject(subject(1))?;
    }
    if matches!(secret, Secret::WrongKey) {
        // Another key answering under the registered credential id.
        let mut impostor = Device::ed25519(9)?;
        impostor.id = device.id.clone();
        device = impostor;
    }
    let challenge = w.login_challenge()?;
    if matches!(secret, Secret::Lapsed) {
        w.clock.advance(Duration::from_secs(300))?;
    }
    let reply = w.finish_login(&device.get(&challenge)?)?;
    assert_eq!(reply.status, 401, "{secret:?}");
    Ok(reply.raw)
}

#[test]
fn a_refused_passkey_sign_in_is_the_same_bytes_whatever_was_wrong() -> Test {
    let unknown = passkey_refusal(Secret::Unknown)?;
    for secret in [Secret::Suspended, Secret::WrongKey, Secret::Lapsed] {
        assert_eq!(passkey_refusal(secret)?, unknown, "{secret:?}");
    }
    Ok(())
}

fn redeem_code(w: &World, code: &str) -> Test<Vec<u8>> {
    let body = binary(&RecoveryRedeem {
        code: BoundedString::new(code)?,
    })?;
    Ok(w.post("/auth/recovery/redeem", None, &body)?.raw)
}

#[test]
fn a_refused_recovery_code_is_the_same_bytes_whatever_was_wrong() -> Test {
    let w = World::open()?;
    let idp = w.sso.identity();
    for n in [1, 2, 3] {
        idp.register_subject(subject(n))?;
    }
    let spent = idp.issue_recovery_codes(subject(1), 1)?;
    let spent = spent.first().ok_or("code")?.to_wire();
    assert_eq!(
        w.post(
            "/auth/recovery/redeem",
            None,
            &binary(&RecoveryRedeem {
                code: BoundedString::new(spent.as_str())?
            })?
        )?
        .status,
        200
    );
    let suspended = idp.issue_recovery_codes(subject(2), 1)?;
    idp.deactivate_subject(subject(2))?;
    let voided = idp.issue_recovery_codes(subject(3), 1)?;
    idp.issue_recovery_codes(subject(3), 1)?;
    let unknown = redeem_code(&w, "not-a-code")?;
    for code in [
        spent.to_string(),
        suspended.first().ok_or("code")?.to_wire().to_string(),
        voided.first().ok_or("code")?.to_wire().to_string(),
    ] {
        assert_eq!(redeem_code(&w, &code)?, unknown);
    }
    Ok(())
}

fn totp_refusal(w: &World, n: u8) -> Test<Vec<u8>> {
    let body = TotpSignIn {
        principal_key: inline(&subject(n).principal_key())?,
        code: BoundedString::new("123456")?,
    };
    Ok(w.post("/auth/totp/verify", None, &binary(&body)?)?.raw)
}

#[test]
fn a_refused_one_time_password_is_the_same_bytes_for_any_subject() -> Test {
    let w = World::open()?;
    let enrolled = w.recover(1)?;
    w.post(
        "/auth/totp/enroll",
        Some(&enrolled),
        &binary(&TotpEnroll { sha256: false })?,
    )?;
    let suspended = w.recover(2)?;
    w.post(
        "/auth/totp/enroll",
        Some(&suspended),
        &binary(&TotpEnroll { sha256: false })?,
    )?;
    w.sso.identity().deactivate_subject(subject(2))?;
    w.recover(3)?;
    let unknown = totp_refusal(&w, 4)?;
    for n in [1, 2, 3] {
        assert_eq!(totp_refusal(&w, n)?, unknown, "subject {n}");
    }
    Ok(())
}

#[test]
fn an_unregistered_client_is_refused_like_a_bad_request() -> Test {
    let w = World::open()?;
    let pkce = pkce(1);
    let unknown = w.get(&authorization(&pkce, &[("client_id", "stranger")]), None)?;
    let misdirected = w.get(
        &authorization(&pkce, &[("redirect_uri", "https://evil.example.com/cb")]),
        None,
    )?;
    assert_eq!(unknown.raw, misdirected.raw);
    let (_, code) = code_for(&w, 1, &pkce)?;
    let body = |client: &str| {
        format!("grant_type=authorization_code&code={code}&redirect_uri={}&client_id={client}&code_verifier={}", encode(CALLBACK), pkce.verifier)
    };
    let stranger = w.form("/oauth/token", &body("stranger"))?;
    let unknown_code = redeem(&w, "not-a-code", CALLBACK, &pkce.verifier)?;
    assert_eq!(stranger.raw, unknown_code.raw);
    assert_eq!(w.form("/oauth/token", &body(CLIENT))?.status, 200);
    let replayed = w.form("/oauth/token", &body(CLIENT))?;
    assert_eq!(replayed.raw, unknown_code.raw);
    Ok(())
}

#[test]
fn a_refused_login_page_step_is_the_same_bytes_for_any_transaction() -> Test {
    let w = World::open()?;
    let cookie = w.recover(1)?;
    let pkce = pkce(2);
    let spent = tx_of(&w.get(&authorization(&pkce, &[]), None)?)?;
    assert_eq!(complete(&w, &cookie, &spent)?.status, 200);
    let lapsed = tx_of(&w.get(&authorization(&pkce, &[]), None)?)?;
    w.clock.advance(Duration::from_secs(600))?;
    let unknown = complete(&w, &cookie, "not-a-transaction")?;
    for tx in [&spent, &lapsed] {
        assert_eq!(complete(&w, &cookie, tx)?.raw, unknown.raw);
        assert_eq!(w.get(&format!("/auth/tx?id={tx}"), None)?.raw, unknown.raw);
    }
    let fresh = tx_of(&w.get(&authorization(&pkce, &[]), None)?)?;
    assert_eq!(complete(&w, "not-a-cookie", &fresh)?.raw, unknown.raw);
    Ok(())
}
