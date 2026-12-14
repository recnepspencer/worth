//! A classical signature never stands in for the hybrid one unless a
//! verifier opted in to that algorithm and that key.
use super::fixture::*;
use aws_lc_rs::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, Ed25519KeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use worth_sso::*;

const EVERY: TokenPolicy = TokenPolicy::InteropAllowed(&[InteropAlg::EdDsa, InteropAlg::Es256]);

/// A ring whose Ed25519 half an attacker has recovered, beside two classical
/// keys its owner could attach for interop.
struct Classical {
    ring: HybridKeyRing,
    recovered: Ed25519KeyPair,
    eddsa: Ed25519KeyPair,
    es256: EcdsaKeyPair,
    hybrid: Parts,
}

impl Classical {
    fn new() -> Test<Self> {
        let custody = Custody::drawing([5; 64])?;
        let (key, _) = HybridSigningKey::create(&custody, custody.binding())?;
        let recovered = Ed25519KeyPair::from_seed_unchecked(&[5; 32])?;
        assert_eq!(
            recovered.public_key().as_ref(),
            key.verifying_key().ed25519()
        );
        let ring = HybridKeyRing::new(key);
        Ok(Self {
            hybrid: Parts::of(&issue(&ring, &claims(b"clerk", 1))?)?,
            ring,
            recovered,
            eddsa: Ed25519KeyPair::from_seed_unchecked(&[6; 32])?,
            es256: EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING)?,
        })
    }

    fn attach(&self) -> Test {
        let id = self.ring.active_key();
        self.ring
            .allow_interop(id, InteropAlg::EdDsa, self.eddsa.public_key().as_ref())?;
        self.ring
            .allow_interop(id, InteropAlg::Es256, self.es256.public_key().as_ref())?;
        Ok(())
    }

    /// The hybrid token's claims under a header naming `alg`, unsigned.
    fn relabelled(&self, alg: &str) -> Test<Parts> {
        Ok(Parts {
            header: header(alg, self.ring.active_key())?,
            signature: Vec::new(),
            ..self.hybrid.clone()
        })
    }

    fn eddsa_token(&self, key: &Ed25519KeyPair) -> Test<String> {
        let mut parts = self.relabelled("EdDSA")?;
        parts.signature = key.sign(&parts.signed()).as_ref().to_vec();
        Ok(parts.token())
    }

    fn es256_token(&self) -> Test<String> {
        let mut parts = self.relabelled("ES256")?;
        let signature = self.es256.sign(&SystemRandom::new(), &parts.signed())?;
        parts.signature = signature.as_ref().to_vec();
        Ok(parts.token())
    }

    fn verify(&self, policy: TokenPolicy, token: &str) -> Result<TokenClaims, Error> {
        self.ring.verifier(policy).verify(token, NOW)
    }
}

#[test]
fn genuine_classical_tokens_pass_only_a_verifier_that_listed_their_algorithm() -> Test {
    let c = Classical::new()?;
    c.attach()?;
    assert_eq!(TokenPolicy::default(), TokenPolicy::HybridPqOnly);
    let only_eddsa = TokenPolicy::InteropAllowed(&[InteropAlg::EdDsa]);
    let only_es256 = TokenPolicy::InteropAllowed(&[InteropAlg::Es256]);
    for (token, listed, unlisted) in [
        (c.eddsa_token(&c.eddsa)?, only_eddsa, only_es256),
        (c.es256_token()?, only_es256, only_eddsa),
    ] {
        for policy in [EVERY, listed] {
            assert_eq!(c.verify(policy, &token)?, claims(b"clerk", 1), "{policy:?}");
            assert_eq!(
                c.ring.verifier(policy).verify(&token, EXPIRY),
                Err(Error::Expired)
            );
        }
        for policy in [
            TokenPolicy::HybridPqOnly,
            TokenPolicy::InteropAllowed(&[]),
            unlisted,
        ] {
            assert_eq!(
                c.verify(policy, &token),
                Err(Error::AlgorithmRefused),
                "{policy:?}"
            );
        }
    }
    for policy in [TokenPolicy::HybridPqOnly, EVERY] {
        assert_eq!(
            c.verify(policy, &c.hybrid.token())?,
            claims(b"clerk", 1),
            "{policy:?}"
        );
    }
    Ok(())
}

#[test]
fn opting_in_to_an_algorithm_admits_no_key_until_one_is_attached() -> Test {
    let c = Classical::new()?;
    for token in [c.eddsa_token(&c.eddsa)?, c.es256_token()?] {
        assert_eq!(c.verify(EVERY, &token), Err(Error::AlgorithmRefused));
    }
    let id = c.ring.active_key();
    let half = c.recovered.public_key().as_ref();
    assert_eq!(
        c.ring.allow_interop(id, InteropAlg::EdDsa, half),
        Err(Error::InteropKeyReused)
    );
    assert!(matches!(
        c.ring.allow_interop(id, InteropAlg::Es256, half),
        Err(Error::KeyRejected { .. })
    ));
    // Neither refusal attached anything.
    let token = c.eddsa_token(&c.recovered)?;
    assert_eq!(c.verify(EVERY, &token), Err(Error::AlgorithmRefused));
    Ok(())
}

#[test]
fn a_recovered_ed25519_half_forges_nothing_under_any_policy() -> Test {
    let c = Classical::new()?;
    c.attach()?;
    let stripped = c.eddsa_token(&c.recovered)?;
    assert_eq!(
        c.verify(TokenPolicy::HybridPqOnly, &stripped),
        Err(Error::AlgorithmRefused)
    );
    assert_eq!(c.verify(EVERY, &stripped), Err(Error::SignatureInvalid));

    let mut parts = c.relabelled("MLDSA65-Ed25519")?;
    let forged = c.recovered.sign(&parts.signed());
    parts.signature = [&[0; ML_DSA_65_SIGNATURE][..], forged.as_ref()].concat();
    for policy in [TokenPolicy::HybridPqOnly, EVERY] {
        assert_eq!(
            c.verify(policy, &parts.token()),
            Err(Error::SignatureInvalid),
            "{policy:?}"
        );
    }
    Ok(())
}

#[test]
fn unsigned_and_unlisted_algorithm_names_are_refused_under_every_policy() -> Test {
    let c = Classical::new()?;
    c.attach()?;
    for alg in [
        "none",
        "None",
        "",
        "eddsa",
        "Ed25519",
        "ML-DSA-65",
        "mldsa65-ed25519",
        "HS256",
        "RS256",
    ] {
        let unsigned = c.relabelled(alg)?;
        let borrowed = Parts {
            signature: c.hybrid.signature.clone(),
            ..unsigned.clone()
        };
        for policy in [TokenPolicy::HybridPqOnly, EVERY] {
            for parts in [&unsigned, &borrowed] {
                assert_eq!(
                    c.verify(policy, &parts.token()),
                    Err(Error::AlgorithmRefused),
                    "{alg:?} under {policy:?}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_json_web_token_is_not_an_access_token() -> Test {
    let c = Classical::new()?;
    c.attach()?;
    let payload = URL_SAFE_NO_PAD.encode(r#"{"sub":"clerk","exp":9999999999}"#);
    for alg in ["none", "EdDSA", "MLDSA65-Ed25519"] {
        let header = URL_SAFE_NO_PAD.encode(format!(r#"{{"alg":"{alg}","typ":"JWT"}}"#));
        let signed = format!("{header}.{payload}");
        let signature = URL_SAFE_NO_PAD.encode(c.eddsa.sign(signed.as_bytes()));
        for token in [format!("{signed}."), format!("{signed}.{signature}")] {
            for policy in [TokenPolicy::HybridPqOnly, EVERY] {
                assert_eq!(c.verify(policy, &token), Err(Error::MalformedToken));
            }
        }
    }
    Ok(())
}
