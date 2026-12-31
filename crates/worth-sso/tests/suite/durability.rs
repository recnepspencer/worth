//! What ends stays ended: no undo, history checkout or reopen of the
//! identity home brings back an ended family, a retired key or a spent
//! grant, and the revocation epoch never falls.
use super::fixture::*;
use worth_sso::*;

const CLERK: u8 = 1;

/// A home with a family ended by sign-out, one ended by reuse, one
/// standing, a retired key, a spent code, and a bookmark from before any
/// of it.
struct Ended {
    signed_out: IssuedSession,
    reused: IssuedSession,
    standing: IssuedSession,
    retired: KeyId,
    code: String,
}

fn ended() -> Test<(Idp, Ended)> {
    let idp = Idp::new()?;
    let (signed_out, reused, standing) = (
        idp.sign_in(CLERK)?,
        idp.sign_in(CLERK)?,
        idp.sign_in(CLERK)?,
    );
    idp.home
        .session(idp.idp.service_principal())?
        .history()
        .bookmark(worth_query_host::BookmarkOp::Create("before"))?;
    let code = idp.idp.issue_code(auth(subject(CLERK)))?;
    idp.idp.exchange_code(&code, AUDIENCE)?;
    idp.idp.logout(signed_out.family_id)?;
    let rotated = idp.idp.rotate_refresh(&reused.refresh, AUDIENCE)?;
    assert_refused!(
        idp.idp.rotate_refresh(&reused.refresh, AUDIENCE),
        Error::TokenReuseDetected
    );
    drop(rotated);
    let retired = idp.idp.rotate_signing_key()?;
    idp.idp.retire_signing_key(retired)?;
    assert_eq!(idp.idp.revocation_epoch()?, 2);
    let ended = Ended {
        signed_out,
        reused,
        standing,
        retired,
        code: code.to_wire().to_string(),
    };
    Ok((idp, ended))
}

/// Every ending in `e` still holds in the home `idp` opens.
fn still_ended(idp: &Idp, e: &Ended) -> Test {
    for gone in [&e.signed_out, &e.reused] {
        assert!(!idp.idp.is_family_active(gone.family_id)?);
        assert_refused!(
            idp.idp.rotate_refresh(&gone.refresh, AUDIENCE),
            Error::FamilyRevoked
        );
    }
    assert!(idp.idp.is_family_active(e.standing.family_id)?);
    assert_eq!(idp.idp.ring().state(e.retired)?, Some(KeyState::Retired));
    assert_refused!(
        idp.tokens().verify(&e.signed_out.access, NOW),
        Error::RetiredKey(id) if id == e.retired
    );
    assert_refused!(
        idp.idp
            .exchange_code(&AuthCode::from_wire(&e.code)?, AUDIENCE),
        Error::TokenReuseDetected
    );
    assert!(idp.idp.revocation_epoch()? >= 2);
    Ok(())
}

#[test]
fn undoing_the_identity_home_brings_back_no_ending() -> Test {
    let (idp, e) = ended()?;
    let session = idp.home.session(idp.idp.service_principal())?;
    // Every ending is a home record or a spent nonce, which undo never
    // reaches: undo whatever history holds, and none returns.
    while session.history().undo(&session.branch_head()?).is_ok() {}
    drop(session);
    still_ended(&idp, &e)?;
    let fresh = idp.reopen()?;
    still_ended(&fresh, &e)
}

#[test]
fn checking_out_history_from_before_the_endings_brings_back_none_of_them() -> Test {
    let (idp, e) = ended()?;
    let session = idp.home.session(idp.idp.service_principal())?;
    session
        .history()
        .bookmark(worth_query_host::BookmarkOp::Goto("before"))?;
    drop(session);
    still_ended(&idp, &e)?;
    let fresh = idp.reopen()?;
    still_ended(&fresh, &e)
}

#[test]
fn a_reopened_identity_home_keeps_every_ending_and_its_epoch() -> Test {
    let (idp, e) = ended()?;
    let epoch = idp.idp.revocation_epoch()?;
    let fresh = idp.reopen()?;
    assert_eq!(fresh.idp.revocation_epoch()?, epoch);
    still_ended(&fresh, &e)?;
    // Replaying the spent code ended the family its exchange began.
    let epoch = epoch + 1;
    assert_eq!(fresh.idp.revocation_epoch()?, epoch);
    fresh.idp.logout_everywhere(subject(CLERK))?;
    assert_eq!(fresh.idp.revocation_epoch()?, epoch + 1);
    assert!(!fresh.idp.is_family_active(e.standing.family_id)?);
    Ok(())
}

#[test]
fn the_revocation_epoch_counts_each_ending_once() -> Test {
    let idp = Idp::new()?;
    let (phone, laptop) = (idp.sign_in(CLERK)?, idp.sign_in(CLERK)?);
    assert_eq!(idp.idp.revocation_epoch()?, 0);
    idp.idp.logout(phone.family_id)?;
    assert_eq!(idp.idp.revocation_epoch()?, 1);
    idp.idp.logout(phone.family_id)?;
    assert_eq!(idp.idp.revocation_epoch()?, 1);
    idp.idp.logout_everywhere(subject(CLERK))?;
    assert_eq!(idp.idp.revocation_epoch()?, 2);
    assert!(!idp.idp.is_family_active(laptop.family_id)?);
    // Signing out everywhere again is a new ending.
    idp.idp.logout_everywhere(subject(CLERK))?;
    assert_eq!(idp.idp.revocation_epoch()?, 3);
    assert_refused!(idp.idp.logout([0; 16]), Error::UnknownGrant);
    Ok(())
}
