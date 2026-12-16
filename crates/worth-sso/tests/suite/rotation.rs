//! Signing keys rotate and retire through the identity home, which keeps
//! each change: a reopened home signs with the same key, still trusts the
//! keys it rotated out, and never trusts a retired one again.
use super::fixture::*;
use worth_sso::*;

struct Rotated {
    idp: Idp,
    tokens: TokenVerifier,
    old: KeyId,
    new: KeyId,
    before: IssuedSession,
    after: IssuedSession,
}

/// One session from each side of a rotation, read through a verifier taken
/// before it.
fn rotated() -> Test<Rotated> {
    let idp = Idp::new()?;
    let tokens = idp.tokens();
    let before = idp.sign_in(1)?;
    let old = idp.idp.rotate_signing_key()?;
    let new = idp.idp.ring().active_key()?;
    let after = idp.sign_in(2)?;
    Ok(Rotated {
        idp,
        tokens,
        old,
        new,
        before,
        after,
    })
}

#[test]
fn a_rotated_out_key_verifies_until_it_is_retired_and_signs_nothing_more() -> Test {
    let r = rotated()?;
    let ring = r.idp.idp.ring();
    assert_ne!(r.old, r.new);
    assert_eq!(ring.active_key()?, r.new);
    assert_eq!(ring.state(r.new)?, Some(KeyState::Active));
    assert_eq!(ring.state(r.old)?, Some(KeyState::Retiring));
    assert_eq!(UnverifiedToken::parse(&r.before.access)?.key_id(), r.old);
    assert_eq!(UnverifiedToken::parse(&r.after.access)?.key_id(), r.new);
    let (one, two) = (claims(subject(1), &r.before), claims(subject(2), &r.after));
    assert_eq!(r.tokens.verify(&r.before.access, NOW)?, one);
    assert_eq!(r.tokens.verify(&r.after.access, NOW)?, two);

    r.idp.idp.retire_signing_key(r.old)?;
    r.idp.idp.retire_signing_key(r.old)?;
    assert_eq!(ring.state(r.old)?, Some(KeyState::Retired));
    assert_refused!(
        r.tokens.verify(&r.before.access, NOW),
        Error::RetiredKey(refused) if refused == r.old
    );
    assert_eq!(r.tokens.verify(&r.after.access, NOW)?, two);
    Ok(())
}

#[test]
fn the_active_key_cannot_be_retired_nor_an_unknown_one() -> Test {
    let r = rotated()?;
    assert_refused!(
        r.idp.idp.retire_signing_key(r.new),
        Error::ActiveKeyCannotRetire
    );
    let stranger = Idp::new()?.idp.ring().active_key()?;
    assert_refused!(
        r.idp.idp.retire_signing_key(stranger),
        Error::UnknownKey(refused) if refused == stranger
    );
    assert_eq!(r.idp.idp.ring().state(r.new)?, Some(KeyState::Active));
    Ok(())
}

#[test]
fn a_reopened_home_signs_with_its_key_and_keeps_every_retirement() -> Test {
    let r = rotated()?;
    assert_eq!(r.idp.idp.rotate_signing_key()?, r.new);
    let (third, middle) = (r.idp.idp.ring().active_key()?, r.new);
    r.idp.idp.retire_signing_key(r.old)?;
    // A verifier reads the home it verifies for, so it keeps it open.
    let Rotated {
        idp,
        tokens,
        old,
        before,
        after,
        ..
    } = r;
    drop(tokens);
    let idp = idp.reopen()?;
    let ring = idp.idp.ring();
    assert_eq!(ring.active_key()?, third);
    assert_eq!(ring.state(middle)?, Some(KeyState::Retiring));
    assert_eq!(ring.state(old)?, Some(KeyState::Retired));
    let tokens = idp.tokens();
    assert_refused!(
        tokens.verify(&before.access, NOW),
        Error::RetiredKey(refused) if refused == old
    );
    assert_eq!(
        tokens.verify(&after.access, NOW)?,
        claims(subject(2), &after)
    );
    let fresh = idp.sign_in(3)?;
    assert_eq!(UnverifiedToken::parse(&fresh.access)?.key_id(), third);
    assert_eq!(
        tokens.verify(&fresh.access, NOW)?,
        claims(subject(3), &fresh)
    );
    Ok(())
}

#[test]
fn a_key_the_ring_never_held_verifies_nothing() -> Test {
    let r = rotated()?;
    let stranger = Idp::new()?;
    let token = stranger.sign_in(1)?.access;
    let id = stranger.idp.ring().active_key()?;
    assert_eq!(r.idp.idp.ring().state(id)?, None);
    assert_refused!(
        r.tokens.verify(&token, NOW),
        Error::UnknownKey(refused) if refused == id
    );

    // Naming a trusted key does not make the stranger's signature its own.
    let relabelled = Parts {
        header: header("MLDSA65-Ed25519", r.new)?,
        ..Parts::of(&token)?
    };
    assert_refused!(
        r.tokens.verify(&relabelled.token(), NOW),
        Error::SignatureInvalid
    );
    Ok(())
}

#[test]
fn public_keys_of_the_wrong_shape_are_refused() -> Test {
    let public = public_key([3; 64])?;
    let (ml_dsa_65, ed25519) = (public.ml_dsa_65(), public.ed25519());
    for (first, second, algorithm) in [
        (ed25519, ml_dsa_65, "ML-DSA-65"),
        (ml_dsa_65.get(1..).unwrap_or_default(), ed25519, "ML-DSA-65"),
        (ml_dsa_65, ed25519.get(1..).unwrap_or_default(), "Ed25519"),
        (ml_dsa_65, &[], "Ed25519"),
    ] {
        assert_refused!(
            HybridVerifyingKey::new(first, second),
            Error::KeyRejected { algorithm: refused } if refused == algorithm
        );
    }
    Ok(())
}
