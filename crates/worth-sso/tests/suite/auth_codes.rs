//! Authorization codes: exchanged once, within their minute, for the
//! session of the terms they were issued for. A replayed code ends the
//! session its first exchange began.
use super::fixture::*;
use std::time::Duration;
use worth_query_decl::PurposeId;
use worth_sso::*;

const CLERK: u8 = 1;

#[test]
fn a_code_begins_the_session_it_was_issued_for() -> Test {
    let idp = Idp::new()?;
    idp.idp.register_subject(subject(CLERK))?;
    let purpose = Some(PurposeId::new(3));
    let code = idp.idp.issue_code(SubjectAuth {
        purpose,
        ..auth(subject(CLERK))
    })?;
    idp.clock.advance(Duration::from_secs(59))?;
    let issued = idp.idp.exchange_code(&code, AUDIENCE)?;
    let claims = idp.tokens().verify(&issued.access, idp.home.clock()?)?;
    assert_eq!(claims.principal_key, subject(CLERK).principal_key());
    assert_eq!(
        (claims.purpose, claims.session_id),
        (purpose, issued.family_id)
    );
    assert!(idp.idp.is_family_active(issued.family_id)?);
    idp.idp.rotate_refresh(&issued.refresh, AUDIENCE)?;
    Ok(())
}

#[test]
fn a_replayed_code_ends_the_session_its_exchange_began() -> Test {
    let idp = Idp::new()?;
    idp.idp.register_subject(subject(CLERK))?;
    let code = idp.idp.issue_code(auth(subject(CLERK)))?;
    let wire = code.to_wire();
    let issued = idp.idp.exchange_code(&code, AUDIENCE)?;
    let sibling = idp.sign_in(CLERK)?;
    let replay = AuthCode::from_wire(&wire)?;
    assert_refused!(
        idp.idp.exchange_code(&replay, AUDIENCE),
        Error::TokenReuseDetected
    );
    assert!(!idp.idp.is_family_active(issued.family_id)?);
    assert!(idp.idp.is_family_active(sibling.family_id)?);
    assert_eq!(idp.idp.revocation_epoch()?, 1);
    // Replayed again, it begins nothing and ends nothing more.
    assert_refused!(
        idp.idp.exchange_code(&replay, AUDIENCE),
        Error::TokenReuseDetected
    );
    assert_eq!(idp.idp.revocation_epoch()?, 1);
    assert_refused!(
        idp.idp.rotate_refresh(&issued.refresh, AUDIENCE),
        Error::FamilyRevoked
    );
    Ok(())
}

#[test]
fn a_refused_exchange_spends_nothing() -> Test {
    let idp = Idp::new()?;
    idp.idp.register_subject(subject(CLERK))?;
    let code = idp.idp.issue_code(auth(subject(CLERK)))?;
    assert_refused!(
        idp.idp.exchange_code(&code, "home-b"),
        Error::AudienceRefused
    );
    let unknown = AuthCode::from_wire(&"A".repeat(43))?;
    assert_refused!(
        idp.idp.exchange_code(&unknown, AUDIENCE),
        Error::UnknownGrant
    );
    idp.idp.exchange_code(&code, AUDIENCE)?;
    Ok(())
}

#[test]
fn a_code_expires_a_minute_after_it_was_issued_and_never_counts_as_used() -> Test {
    let idp = Idp::new()?;
    idp.idp.register_subject(subject(CLERK))?;
    let code = idp.idp.issue_code(auth(subject(CLERK)))?;
    idp.clock.advance(Duration::from_secs(60))?;
    for _ in 0..2 {
        assert_refused!(idp.idp.exchange_code(&code, AUDIENCE), Error::Expired);
    }
    assert_eq!(idp.idp.revocation_epoch()?, 0);
    Ok(())
}

#[test]
fn a_code_of_a_subject_deactivated_since_begins_nothing() -> Test {
    let idp = Idp::new()?;
    idp.idp.register_subject(subject(CLERK))?;
    let code = idp.idp.issue_code(auth(subject(CLERK)))?;
    idp.idp.deactivate_subject(subject(CLERK))?;
    assert_refused!(
        idp.idp.exchange_code(&code, AUDIENCE),
        Error::PrincipalSuspended
    );
    assert_refused!(
        idp.idp.issue_code(auth(subject(CLERK))),
        Error::PrincipalSuspended
    );
    Ok(())
}

#[test]
fn a_short_exchange_window_keeps_the_expired_grant_recognizable() -> Test {
    let idp = Idp::new()?;
    let policy = SsoLifetimePolicy {
        code_exchange: worth_query_host::TickSpan::from_secs(2).ok_or("exchange")?,
        ..Default::default()
    };
    let service = WorthSso::open(
        &idp.home,
        &idp.custody.key_custody(),
        SsoConfig::new("https://login.example.com")?.lifetimes(policy),
    )?;
    let home = service.identity();
    home.register_subject(subject(CLERK))?;
    let code = home.issue_code(auth(subject(CLERK)))?;
    idp.clock.advance(Duration::from_secs(2))?;
    assert_refused!(home.exchange_code(&code, AUDIENCE), Error::Expired);
    let invalid = SsoLifetimePolicy {
        code_retention: worth_query_host::TickSpan::ONE,
        ..policy
    };
    assert!(matches!(
        IdentityHome::open_with_lifetimes(idp.home.clone(), idp.custody.key_custody(), invalid),
        Err(Error::InvalidConfig)
    ));
    Ok(())
}
