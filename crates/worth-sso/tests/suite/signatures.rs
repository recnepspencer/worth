use super::fixture::*;
use worth_query_host::PurposeId;
use worth_sso::*;

const SEEDS: [u8; 64] = [4; 64];

struct Issued {
    key: HybridVerifyingKey,
    tokens: TokenVerifier,
    idp: Idp,
    parts: Parts,
}

fn issued() -> Test<Issued> {
    let idp = Idp::drawing(SEEDS)?;
    Ok(Issued {
        key: public_key(SEEDS)?,
        tokens: idp.tokens(),
        parts: Parts::of(&idp.sign_in(1)?.access)?,
        idp,
    })
}

#[test]
fn both_standard_algorithms_sign_the_documented_bytes() -> Test {
    let issued = issued()?;
    assert_eq!(
        issued.parts.header,
        header("MLDSA65-Ed25519", issued.key.key_id())?
    );
    assert_eq!(
        issued.parts.signature.len(),
        ML_DSA_65_SIGNATURE + ED25519_SIGNATURE
    );
    assert_eq!(issued.parts.verify_halves(&issued.key), (true, true));
    Ok(())
}

#[test]
fn verified_claims_are_exactly_the_claims_signed() -> Test {
    let issued = issued()?;
    let longest = "a".repeat(128);
    for purpose in [None, Some(PurposeId::new(0)), Some(PurposeId::new(7))] {
        for audience in ["b", AUDIENCE, &longest] {
            let auth = SubjectAuth {
                purpose,
                audience,
                ..auth(subject(1))
            };
            let session = issued.idp.idp.issue_session(auth)?;
            let tokens = issued.idp.idp.verifier(TokenPolicy::HybridPqOnly, audience);
            let expected = TokenClaims {
                purpose,
                audience: audience.into(),
                ..claims(subject(1), &session)
            };
            assert_eq!(tokens.verify(&session.access, NOW)?, expected);
        }
    }
    for audience in ["", &"a".repeat(129)] {
        let auth = SubjectAuth {
            audience,
            ..auth(subject(1))
        };
        let refused = issued.idp.idp.issue_session(auth);
        assert!(matches!(refused, Err(Error::SessionRefused)), "{refused:?}");
    }
    Ok(())
}

#[test]
fn a_flipped_bit_in_either_half_refuses_the_token_though_the_other_half_verifies() -> Test {
    let issued = issued()?;
    let end = ML_DSA_65_SIGNATURE + ED25519_SIGNATURE;
    for (indexes, halves) in [
        (
            [0, 1_600, ML_DSA_65_SIGNATURE - 1],
            // Only the Ed25519 half still verifies.
            (false, true),
        ),
        ([ML_DSA_65_SIGNATURE, end - 32, end - 1], (true, false)),
    ] {
        for index in indexes {
            let parts = Parts {
                signature: flip(&issued.parts.signature, index)?,
                ..issued.parts.clone()
            };
            assert_eq!(parts.verify_halves(&issued.key), halves, "{index}");
            assert_refused!(
                issued.tokens.verify(&parts.token(), NOW),
                Error::SignatureInvalid,
                index
            );
        }
    }
    Ok(())
}

#[test]
fn valid_halves_from_different_tokens_do_not_combine() -> Test {
    let issued = issued()?;
    let other = Parts::of(&issued.idp.sign_in(2)?.access)?;
    let (ml_dsa_65, ed25519) = issued.parts.halves();
    for signature in [
        [ml_dsa_65, other.halves().1].concat(),
        [other.halves().0, ed25519].concat(),
        [ed25519, ml_dsa_65].concat(),
        ml_dsa_65.to_vec(),
        ed25519.to_vec(),
        [&issued.parts.signature, &[0][..]].concat(),
        Vec::new(),
    ] {
        let parts = Parts {
            signature,
            ..issued.parts.clone()
        };
        assert_refused!(
            issued.tokens.verify(&parts.token(), NOW),
            Error::SignatureInvalid
        );
    }
    Ok(())
}

#[test]
fn every_header_and_payload_byte_is_signed() -> Test {
    let issued = issued()?;
    for index in 0..issued.parts.payload.len() {
        let parts = Parts {
            payload: flip(&issued.parts.payload, index)?,
            ..issued.parts.clone()
        };
        // Refused for its signature, before any claim is read.
        assert_refused!(
            issued.tokens.verify(&parts.token(), NOW),
            Error::SignatureInvalid,
            index
        );
    }
    for index in 0..issued.parts.header.len() {
        let parts = Parts {
            header: flip(&issued.parts.header, index)?,
            ..issued.parts.clone()
        };
        assert!(
            issued.tokens.verify(&parts.token(), NOW).is_err(),
            "header byte {index}"
        );
    }
    Ok(())
}

#[test]
fn only_the_canonical_text_of_a_token_is_read() -> Test {
    let issued = issued()?;
    let token = issued.parts.token();
    issued.tokens.verify(&token, NOW)?;
    let two_segments = token.rsplit_once('.').ok_or("no signature")?.0;
    for altered in [
        String::new(),
        "..".to_owned(),
        two_segments.to_owned(),
        format!("{token}."),
        format!("{token}="),
        format!(" {token}"),
        format!("{token}{}", "A".repeat(8 * 1024)),
    ] {
        assert_refused!(issued.tokens.verify(&altered, NOW), Error::MalformedToken);
    }
    Ok(())
}

#[test]
fn an_application_domain_signature_verifies_only_in_its_own_domain() -> Test {
    let custody = Custody::drawing(SEEDS)?;
    let (key, _) = HybridSigningKey::create(&custody, custody.binding())?;
    let public = key.verifying_key();
    let signature = key.sign_in_domain(b"acme.lease.v1\0", b"job 7")?;
    public.verify_in_domain(b"acme.lease.v1\0", b"job 7", &signature)?;
    assert_refused!(
        public.verify_in_domain(b"acme.lease.v2\0", b"job 7", &signature),
        Error::SignatureInvalid
    );
    assert_refused!(
        public.verify_in_domain(b"acme.lease.v1\0", b"job 8", &signature),
        Error::SignatureInvalid
    );
    // A domain of this crate's own, or one that does not end in its only
    // NUL, could frame the same bytes as a token, delta or ID token.
    for domain in [
        &b"worth.sso.access-token.v1\0"[..],
        b"acme.lease.v1",
        b"acme\0lease\0",
        b"\0",
        b"",
    ] {
        assert_refused!(
            key.sign_in_domain(domain, b"job 7"),
            Error::DomainRefused,
            domain
        );
        assert_refused!(
            public.verify_in_domain(domain, b"job 7", &signature),
            Error::DomainRefused,
            domain
        );
    }
    Ok(())
}
