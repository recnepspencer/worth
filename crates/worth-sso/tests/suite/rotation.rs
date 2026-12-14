use super::fixture::*;
use worth_sso::*;

struct Rotated {
    ring: HybridKeyRing,
    tokens: TokenVerifier,
    old: KeyId,
    new: KeyId,
    before: String,
    after: String,
}

/// One token from each side of a rotation, read through a verifier that was
/// taken before it.
fn rotated() -> Test<Rotated> {
    let ring = HybridKeyRing::new(signing_key()?);
    let tokens = ring.verifier(TokenPolicy::HybridPqOnly);
    let before = issue(&ring, &claims(b"clerk", 1))?;
    let next = signing_key()?;
    let new = next.key_id();
    let old = ring.rotate(next)?;
    let after = issue(&ring, &claims(b"clerk", 2))?;
    Ok(Rotated {
        ring,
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
    assert_eq!(r.ring.active_key(), r.new);
    assert_eq!(r.ring.state(r.new), Some(KeyState::Active));
    assert_eq!(r.ring.state(r.old), Some(KeyState::Retiring));
    assert_eq!(UnverifiedToken::parse(&r.before)?.key_id(), r.old);
    assert_eq!(UnverifiedToken::parse(&r.after)?.key_id(), r.new);
    assert_eq!(r.tokens.verify(&r.before, NOW)?, claims(b"clerk", 1));
    assert_eq!(r.tokens.verify(&r.after, NOW)?, claims(b"clerk", 2));

    r.ring.retire(r.old)?;
    r.ring.retire(r.old)?;
    assert_eq!(r.ring.state(r.old), Some(KeyState::Retired));
    assert_eq!(
        r.tokens.verify(&r.before, NOW),
        Err(Error::RetiredKey(r.old))
    );
    assert_eq!(r.tokens.verify(&r.after, NOW)?, claims(b"clerk", 2));
    Ok(())
}

#[test]
fn the_active_key_cannot_be_retired_and_a_retired_key_cannot_return() -> Test {
    let custody = Custody::new()?;
    let (first, sealed) = HybridSigningKey::create(&custody, custody.binding())?;
    let reopen = || HybridSigningKey::open(&custody, custody.binding(), &sealed);
    let public = first.verifying_key().clone();
    let id = first.key_id();
    let ring = HybridKeyRing::new(first);
    assert_eq!(ring.retire(id), Err(Error::ActiveKeyCannotRetire));
    assert_eq!(ring.rotate(reopen()?), Err(Error::KeyAlreadyKnown(id)));

    ring.rotate(signing_key()?)?;
    let known = Err(Error::KeyAlreadyKnown(id));
    assert_eq!(ring.rotate(reopen()?), known);
    ring.retire(id)?;
    assert_eq!(ring.rotate(reopen()?), known);
    assert_eq!(ring.admit_retiring(public), Err(Error::KeyAlreadyKnown(id)));
    assert_eq!(ring.state(id), Some(KeyState::Retired));
    Ok(())
}

#[test]
fn a_key_the_ring_never_held_verifies_nothing() -> Test {
    let r = rotated()?;
    let stranger = HybridKeyRing::new(signing_key()?);
    let token = issue(&stranger, &claims(b"clerk", 1))?;
    let id = stranger.active_key();
    assert_eq!(r.ring.state(id), None);
    assert_eq!(r.ring.retire(id), Err(Error::UnknownKey(id)));
    assert_eq!(r.tokens.verify(&token, NOW), Err(Error::UnknownKey(id)));

    // Naming a trusted key does not make the stranger's signature its own.
    let relabelled = Parts {
        header: header("MLDSA65-Ed25519", r.new)?,
        ..Parts::of(&token)?
    };
    assert_eq!(
        r.tokens.verify(&relabelled.token(), NOW),
        Err(Error::SignatureInvalid)
    );
    Ok(())
}

#[test]
fn a_reopened_ring_honours_tokens_of_the_keys_it_readmits() -> Test {
    let custody = Custody::new()?;
    let (old, _) = HybridSigningKey::create(&custody, custody.binding())?;
    let (new, sealed) = HybridSigningKey::create(&custody, custody.binding())?;
    let exported = old.verifying_key();
    let public = HybridVerifyingKey::new(exported.ml_dsa_65(), exported.ed25519())?;
    let id = public.key_id();
    let ring = HybridKeyRing::new(old);
    let token = issue(&ring, &claims(b"clerk", 1))?;
    ring.rotate(new)?;

    let reopened = HybridKeyRing::new(HybridSigningKey::open(
        &custody,
        custody.binding(),
        &sealed,
    )?);
    let tokens = reopened.verifier(TokenPolicy::HybridPqOnly);
    assert_eq!(tokens.verify(&token, NOW), Err(Error::UnknownKey(id)));
    reopened.admit_retiring(public)?;
    assert_eq!(reopened.state(id), Some(KeyState::Retiring));
    assert_eq!(tokens.verify(&token, NOW)?, claims(b"clerk", 1));
    Ok(())
}

#[test]
fn public_keys_of_the_wrong_shape_are_refused() -> Test {
    let key = signing_key()?;
    let public = key.verifying_key();
    let (ml_dsa_65, ed25519) = (public.ml_dsa_65(), public.ed25519());
    for (first, second, algorithm) in [
        (ed25519, ml_dsa_65, "ML-DSA-65"),
        (ml_dsa_65.get(1..).unwrap_or_default(), ed25519, "ML-DSA-65"),
        (ml_dsa_65, ed25519.get(1..).unwrap_or_default(), "Ed25519"),
        (ml_dsa_65, &[], "Ed25519"),
    ] {
        assert_eq!(
            HybridVerifyingKey::new(first, second).err(),
            Some(Error::KeyRejected { algorithm })
        );
    }
    Ok(())
}
