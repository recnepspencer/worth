use super::fixture::*;
use worth_query_host::PurposeId;
use worth_sso::*;

struct Issued {
    key: HybridVerifyingKey,
    tokens: TokenVerifier,
    ring: HybridKeyRing,
    parts: Parts,
}

fn issued() -> Test<Issued> {
    let key = signing_key()?;
    let public = key.verifying_key().clone();
    let ring = HybridKeyRing::new(key);
    Ok(Issued {
        key: public,
        tokens: ring.verifier(TokenPolicy::HybridPqOnly),
        parts: Parts::of(&issue(&ring, &claims(b"clerk", 1))?)?,
        ring,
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
    for purpose in [None, Some(PurposeId::new(0)), Some(PurposeId::new(7))] {
        for principal in [&[0_u8][..], b"clerk", &[b'k'; 256]] {
            let claims = TokenClaims {
                purpose,
                ..claims(principal, 9)
            };
            let token = issue(&issued.ring, &claims)?;
            assert_eq!(issued.tokens.verify(&token, NOW)?, claims);
        }
    }
    for principal in [&[][..], &[b'k'; 257]] {
        assert_eq!(
            WorthTokenCodec::default().encode(&issued.ring, &claims(principal, 9)),
            Err(Error::ClaimsRefused)
        );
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
            assert_eq!(
                issued.tokens.verify(&parts.token(), NOW),
                Err(Error::SignatureInvalid),
                "{index}"
            );
        }
    }
    Ok(())
}

#[test]
fn valid_halves_from_different_tokens_do_not_combine() -> Test {
    let issued = issued()?;
    let other = Parts::of(&issue(&issued.ring, &claims(b"teller", 2))?)?;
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
        assert_eq!(
            issued.tokens.verify(&parts.token(), NOW),
            Err(Error::SignatureInvalid)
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
        assert_eq!(
            issued.tokens.verify(&parts.token(), NOW),
            Err(Error::SignatureInvalid),
            "payload byte {index}"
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
        assert_eq!(
            issued.tokens.verify(&altered, NOW),
            Err(Error::MalformedToken)
        );
    }
    Ok(())
}
