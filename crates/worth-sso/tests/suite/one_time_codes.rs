//! Recovery codes and time-based one-time passwords over the `/auth`
//! routes: each signs in once, and a code computed here from RFC 6238 and
//! RFC 4648, not by the provider, is the one it accepts.
use super::{fixture::*, sso_world::*};
use aws_lc_rs::hmac::{self, HMAC_SHA1_FOR_LEGACY_USE_ONLY, HMAC_SHA256};
use std::time::Duration;
use worth_query_decl::BoundedString;

/// RFC 4648 base32, unpadded.
fn base32(text: &str) -> Test<Vec<u8>> {
    let (mut out, mut buffer, mut bits) = (Vec::new(), 0u32, 0u32);
    for c in text.bytes() {
        let value = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"
            .iter()
            .position(|a| *a == c);
        buffer = (buffer << 5) | u32::try_from(value.ok_or("base32")?)?;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((buffer >> bits) & 0xff)?);
        }
    }
    Ok(out)
}

/// RFC 6238's code of `seed` for the 30-second step holding `micros`.
fn totp(seed: &[u8], sha256: bool, micros: i64) -> Test<String> {
    let alg = if sha256 {
        HMAC_SHA256
    } else {
        HMAC_SHA1_FOR_LEGACY_USE_ONLY
    };
    let mac = hmac::sign(
        &hmac::Key::new(alg, seed),
        &(micros / 30_000_000).to_be_bytes(),
    );
    let mac = mac.as_ref();
    let at = usize::from(mac.last().ok_or("mac")? & 0x0f);
    let word = u32::from_be_bytes(mac.get(at..at + 4).ok_or("mac")?.try_into()?);
    Ok(format!("{:06}", (word & 0x7fff_ffff) % 1_000_000))
}

fn redeem(w: &World, code: &str) -> Test<Reply> {
    let body = binary(&RecoveryRedeem {
        code: BoundedString::new(code)?,
    })?;
    w.post("/auth/recovery/redeem", None, &body)
}

struct Enrolled {
    seed: Vec<u8>,
    sha256: bool,
}

fn enroll(w: &World, cookie: &str, sha256: bool) -> Test<Enrolled> {
    let body = binary(&TotpEnroll { sha256 })?;
    let secret = w
        .post("/auth/totp/enroll", Some(cookie), &body)?
        .decode::<TotpSecret>()?;
    let name = if sha256 { "SHA256" } else { "SHA1" };
    let uri = secret.uri.as_str();
    assert!(
        uri.starts_with("otpauth://totp/app.example.com?secret="),
        "{uri}"
    );
    assert!(
        uri.contains(&format!("&algorithm={name}&digits=6&period=30")),
        "{uri}"
    );
    assert_eq!(base32(secret.secret.as_str())?.len(), 32);
    Ok(Enrolled {
        seed: base32(secret.secret.as_str())?,
        sha256,
    })
}

fn verify(w: &World, n: u8, code: &str) -> Test<Reply> {
    let body = TotpSignIn {
        principal_key: inline(&subject(n).principal_key())?,
        code: BoundedString::new(code)?,
    };
    w.post("/auth/totp/verify", None, &binary(&body)?)
}

fn now(w: &World) -> Test<i64> {
    Ok(worth_value::Clock::wall(&*w.clock)?.unix_micros())
}

#[test]
fn a_recovery_code_signs_in_once() -> Test {
    let w = World::open()?;
    let idp = w.sso.identity();
    idp.register_subject(subject(1))?;
    let codes = idp.issue_recovery_codes(subject(1), 3)?;
    let [first, second, _] = <[_; 3]>::try_from(codes).map_err(|_| "three codes")?;
    let signed_in = redeem(&w, &first.to_wire())?;
    let session = signed_in.decode::<BrowserSession>()?;
    assert_eq!(
        session.principal_key.as_bytes(),
        &*subject(1).principal_key()
    );
    let spent = redeem(&w, &first.to_wire())?;
    assert_eq!((spent.status, spent.body.len()), (401, 0));
    assert_eq!(redeem(&w, &second.to_wire())?.status, 200);
    Ok(())
}

#[test]
fn a_new_set_of_recovery_codes_voids_the_last() -> Test {
    let w = World::open()?;
    let idp = w.sso.identity();
    idp.register_subject(subject(1))?;
    let old = idp.issue_recovery_codes(subject(1), 2)?;
    let new = idp.issue_recovery_codes(subject(1), 1)?;
    for code in &old {
        assert_eq!(redeem(&w, &code.to_wire())?.status, 401);
    }
    assert_eq!(
        redeem(&w, &new.first().ok_or("code")?.to_wire())?.status,
        200
    );
    assert!(idp.issue_recovery_codes(subject(1), 0).is_err());
    assert!(idp.issue_recovery_codes(subject(1), 17).is_err());
    Ok(())
}

#[test]
fn a_deactivated_subject_redeems_nothing() -> Test {
    let w = World::open()?;
    let idp = w.sso.identity();
    idp.register_subject(subject(1))?;
    let code = idp.issue_recovery_codes(subject(1), 1)?;
    idp.deactivate_subject(subject(1))?;
    assert_eq!(
        redeem(&w, &code.first().ok_or("code")?.to_wire())?.status,
        401
    );
    Ok(())
}

#[test]
fn each_totp_step_signs_in_once_with_either_hmac() -> Test {
    for sha256 in [false, true] {
        let w = World::open()?;
        let cookie = w.recover(1)?;
        let enrolled = enroll(&w, &cookie, sha256)?;
        w.clock.advance(Duration::from_secs(95))?;
        let code = totp(&enrolled.seed, enrolled.sha256, now(&w)?)?;
        let reply = verify(&w, 1, &code)?;
        assert_eq!(
            reply.decode::<BrowserSession>()?.principal_key.as_bytes(),
            &*subject(1).principal_key()
        );
        reply.cookie()?;
        // The same code, replayed within its 30 seconds, is refused.
        assert_eq!(verify(&w, 1, &code)?.status, 401);
        w.clock.advance(Duration::from_secs(10))?;
        assert_eq!(verify(&w, 1, &code)?.status, 401);
    }
    Ok(())
}

#[test]
fn a_totp_code_of_the_last_step_is_accepted_and_older_ones_are_not() -> Test {
    let w = World::open()?;
    let cookie = w.recover(1)?;
    let enrolled = enroll(&w, &cookie, false)?;
    w.clock.advance(Duration::from_secs(120))?;
    let at = now(&w)?;
    let previous = totp(&enrolled.seed, false, at - 30_000_000)?;
    let older = totp(&enrolled.seed, false, at - 60_000_000)?;
    let next = totp(&enrolled.seed, false, at + 30_000_000)?;
    assert_eq!(verify(&w, 1, &older)?.status, 401);
    assert_eq!(verify(&w, 1, &next)?.status, 401);
    assert_eq!(verify(&w, 1, &previous)?.status, 200);
    // The current step is still its own, once.
    assert_eq!(
        verify(&w, 1, &totp(&enrolled.seed, false, at)?)?.status,
        200
    );
    Ok(())
}

#[test]
fn ten_wrong_totp_codes_refuse_the_subject_until_the_next_hour() -> Test {
    let w = World::open()?;
    let cookie = w.recover(1)?;
    let enrolled = enroll(&w, &cookie, true)?;
    for wrong in 0..10 {
        let code = totp(&enrolled.seed, true, now(&w)?)?;
        let guess = format!("{:06}", (code.parse::<u32>()? + 1 + wrong) % 1_000_000);
        assert_eq!(verify(&w, 1, &guess)?.status, 401);
    }
    let right = totp(&enrolled.seed, true, now(&w)?)?;
    assert_eq!(verify(&w, 1, &right)?.status, 401);
    w.clock.advance(Duration::from_secs(3600))?;
    let right = totp(&enrolled.seed, true, now(&w)?)?;
    assert_eq!(verify(&w, 1, &right)?.status, 200);
    Ok(())
}

#[test]
fn totp_needs_an_enrolment_and_an_active_subject() -> Test {
    let w = World::open()?;
    w.recover(1)?;
    assert_eq!(verify(&w, 1, "000000")?.status, 401);
    let enroll_without_cookie = w.post(
        "/auth/totp/enroll",
        None,
        &binary(&TotpEnroll { sha256: false })?,
    )?;
    assert_eq!(enroll_without_cookie.status, 401);
    let cookie = w.recover(2)?;
    let enrolled = enroll(&w, &cookie, false)?;
    w.sso.identity().deactivate_subject(subject(2))?;
    assert_eq!(
        verify(&w, 2, &totp(&enrolled.seed, false, now(&w)?)?)?.status,
        401
    );
    Ok(())
}
