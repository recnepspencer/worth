//! Refresh rotation: only a family's newest refresh token rotates it, any
//! other one it issued ends it, and nothing rotates past its refresh
//! lifetime.
use super::fixture::*;
use std::{sync::Barrier, thread, time::Duration};
use worth_query_host::Timestamp;
use worth_sso::*;

const CLERK: u8 = 1;
const TICK: Duration = Duration::from_micros(1);

fn at(micros: i64) -> Timestamp {
    Timestamp::from_unix_micros(micros)
}

#[test]
fn each_rotation_issues_tokens_of_the_same_family_and_retires_the_one_presented() -> Test {
    let idp = Idp::new()?;
    let first = idp.sign_in(CLERK)?;
    idp.clock.advance(Duration::from_secs(1))?;
    let second = idp.idp.rotate_refresh(&first.refresh, AUDIENCE)?;
    assert_eq!(second.family_id, first.family_id);
    assert_ne!(second.refresh.digest(), first.refresh.digest());
    assert_eq!(second.expires_at, at(NOW.unix_micros() + 6_000_000));
    assert_eq!(second.refresh_expires_at, first.refresh_expires_at);
    assert_eq!(
        idp.tokens().verify(&second.access, at(2_000_000))?,
        TokenClaims {
            expires_at: second.expires_at,
            ..claims(subject(CLERK), &first)
        }
    );
    let third = idp.idp.rotate_refresh(&second.refresh, AUDIENCE)?;
    assert_eq!(third.family_id, first.family_id);
    assert!(idp.idp.is_family_active(first.family_id)?);
    Ok(())
}

#[test]
fn presenting_any_used_refresh_token_ends_the_family_it_rotated() -> Test {
    let idp = Idp::new()?;
    // The second used token is the one just rotated away; the first is
    // older still. Either one ends the family.
    for oldest in [true, false] {
        let first = idp.sign_in(CLERK)?;
        let second = idp.idp.rotate_refresh(&first.refresh, AUDIENCE)?;
        let third = idp.idp.rotate_refresh(&second.refresh, AUDIENCE)?;
        let replayed = if oldest {
            &first.refresh
        } else {
            &second.refresh
        };
        let epoch = idp.idp.revocation_epoch()?;
        assert_refused!(
            idp.idp.rotate_refresh(replayed, AUDIENCE),
            Error::TokenReuseDetected,
            oldest
        );
        assert!(!idp.idp.is_family_active(first.family_id)?);
        assert_eq!(idp.idp.revocation_epoch()?, epoch + 1);
        let front_door = idp.idp.authenticator(TokenPolicy::HybridPqOnly, AUDIENCE);
        let bearer = format!("Bearer {}", third.access).parse()?;
        let headers = http::HeaderMap::from_iter([(http::header::AUTHORIZATION, bearer)]);
        assert_refused!(front_door.verify(&headers, NOW), Error::FamilyRevoked);
        // The newest token is refused too, and the family stays ended.
        for later in [&third.refresh, replayed] {
            assert_refused!(
                idp.idp.rotate_refresh(later, AUDIENCE),
                Error::FamilyRevoked
            );
        }
        assert_eq!(idp.idp.revocation_epoch()?, epoch + 1);
    }
    Ok(())
}

#[test]
fn a_refusal_before_the_spend_leaves_the_token_able_to_rotate() -> Test {
    let idp = Idp::new()?;
    let first = idp.sign_in(CLERK)?;
    assert_refused!(
        idp.idp.rotate_refresh(&first.refresh, "home-b"),
        Error::AudienceRefused
    );
    let unknown = RefreshTokenSecret::from_wire(&"A".repeat(43))?;
    assert_refused!(
        idp.idp.rotate_refresh(&unknown, AUDIENCE),
        Error::UnknownGrant
    );
    idp.idp.rotate_refresh(&first.refresh, AUDIENCE)?;
    assert_eq!(idp.idp.revocation_epoch()?, 0);
    Ok(())
}

#[test]
fn a_family_rotates_until_the_instant_its_refresh_lifetime_ends() -> Test {
    let idp = Idp::new()?;
    let first = idp.sign_in(CLERK)?;
    assert_eq!(first.refresh_expires_at, at(NOW.unix_micros() + 60_000_000));
    idp.clock.advance(REFRESH_TTL.saturating_sub(TICK))?;
    let last = idp.idp.rotate_refresh(&first.refresh, AUDIENCE)?;
    // The last access token expires with the family, not a full TTL later.
    assert_eq!(last.expires_at, first.refresh_expires_at);
    idp.clock.advance(TICK)?;
    for _ in 0..2 {
        assert_refused!(
            idp.idp.rotate_refresh(&last.refresh, AUDIENCE),
            Error::Expired
        );
    }
    assert!(!idp.idp.is_family_active(first.family_id)?);
    // Expiry is no reuse: nothing ended and nothing was spent.
    assert_eq!(idp.idp.revocation_epoch()?, 0);
    Ok(())
}

#[test]
fn an_access_token_admits_until_the_microsecond_it_expires() -> Test {
    let idp = Idp::new()?;
    let issued = idp.sign_in(CLERK)?;
    assert_eq!(issued.expires_at, EXPIRY);
    let before = at(EXPIRY.unix_micros() - 1);
    assert_eq!(
        idp.tokens().verify(&issued.access, before)?.expires_at,
        EXPIRY
    );
    assert_refused!(idp.tokens().verify(&issued.access, EXPIRY), Error::Expired);
    Ok(())
}

#[test]
fn sessions_are_refused_terms_that_could_not_be_honoured() -> Test {
    let idp = Idp::new()?;
    idp.idp.register_subject(subject(CLERK))?;
    let base = auth(subject(CLERK));
    let long = "a".repeat(129);
    for refused in [
        SubjectAuth {
            audience: "",
            ..base
        },
        SubjectAuth {
            audience: &long,
            ..base
        },
        SubjectAuth {
            ttl: Duration::ZERO,
            ..base
        },
        SubjectAuth {
            refresh_ttl: TTL.saturating_sub(TICK),
            ..base
        },
    ] {
        assert_refused!(
            idp.idp.issue_session(refused),
            Error::SessionRefused,
            refused
        );
        assert_refused!(idp.idp.issue_code(refused), Error::SessionRefused, refused);
    }
    let equal = idp.idp.issue_session(SubjectAuth {
        refresh_ttl: TTL,
        ..base
    })?;
    assert_eq!(equal.expires_at, equal.refresh_expires_at);
    assert_refused!(
        idp.idp.issue_session(auth(subject(9))),
        Error::PrincipalSuspended
    );
    Ok(())
}

#[test]
fn racing_rotations_of_one_token_rotate_it_at_most_once_and_end_its_family() -> Test {
    const RACERS: usize = 8;
    let idp = Idp::new()?;
    let first = idp.sign_in(CLERK)?;
    let wire = first.refresh.to_wire();
    let start = Barrier::new(RACERS);
    let outcomes = thread::scope(|scope| {
        let racers: Vec<_> = (0..RACERS)
            .map(|_| {
                let copy = RefreshTokenSecret::from_wire(&wire);
                let (idp, start) = (&idp.idp, &start);
                scope.spawn(move || {
                    start.wait();
                    idp.rotate_refresh(&copy?, AUDIENCE)
                })
            })
            .collect();
        racers
            .into_iter()
            .map(|racer| racer.join())
            .collect::<Vec<_>>()
    });
    let mut rotated = Vec::new();
    let mut reused = 0;
    for outcome in outcomes {
        match outcome.map_err(|_| "a racer panicked")? {
            Ok(issued) => rotated.push(issued),
            Err(Error::TokenReuseDetected) => reused += 1,
            Err(Error::FamilyRevoked) => {}
            Err(other) => return Err(other.into()),
        }
    }
    // The first to commit rotates; the next one in ends the family.
    assert_eq!(rotated.len(), 1);
    assert!(reused >= 1);
    assert!(!idp.idp.is_family_active(first.family_id)?);
    assert_eq!(idp.idp.revocation_epoch()?, 1);
    for issued in &rotated {
        assert_refused!(
            idp.idp.rotate_refresh(&issued.refresh, AUDIENCE),
            Error::FamilyRevoked
        );
    }
    Ok(())
}

#[test]
fn a_refresh_token_crosses_the_wire_whole_or_not_at_all() -> Test {
    let idp = Idp::new()?;
    let first = idp.sign_in(CLERK)?;
    let wire = first.refresh.to_wire();
    assert_eq!(wire.len(), 43);
    let back = RefreshTokenSecret::from_wire(&wire)?;
    assert_eq!(back.digest(), first.refresh.digest());
    for malformed in [
        &wire[..42],
        &format!("{}A", *wire),
        "!".repeat(43).as_str(),
        "",
    ] {
        assert_refused!(
            RefreshTokenSecret::from_wire(malformed),
            Error::MalformedGrant,
            malformed
        );
    }
    let debug = format!("{:?}", first.refresh);
    assert!(!debug.contains(&*wire), "the secret leaked into {debug}");
    idp.idp.rotate_refresh(&back, AUDIENCE)?;
    Ok(())
}
