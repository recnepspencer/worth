//! A classical signature never stands in for the hybrid one unless a
//! verifier opted in to that algorithm and that key.
use super::{
    fixture::*,
    formal_vectors::{lean_vector, HYBRID_SIG},
};
use aws_lc_rs::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, Ed25519KeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use worth_sso::*;

const EVERY: TokenPolicy = TokenPolicy::InteropAllowed(&[InteropAlg::EdDsa, InteropAlg::Es256]);

/// An identity home whose Ed25519 half an attacker has recovered, beside
/// two classical keys its owner could attach for interop.
struct Classical {
    idp: Idp,
    recovered: Ed25519KeyPair,
    eddsa: Ed25519KeyPair,
    es256: EcdsaKeyPair,
    session: IssuedSession,
    hybrid: Parts,
}

impl Classical {
    fn new() -> Test<Self> {
        let idp = Idp::drawing([5; 64])?;
        let recovered = Ed25519KeyPair::from_seed_unchecked(&[5; 32])?;
        assert_eq!(
            recovered.public_key().as_ref(),
            public_key([5; 64])?.ed25519()
        );
        let session = idp.sign_in(1)?;
        Ok(Self {
            hybrid: Parts::of(&session.access)?,
            session,
            idp,
            recovered,
            eddsa: Ed25519KeyPair::from_seed_unchecked(&[6; 32])?,
            es256: EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING)?,
        })
    }

    fn id(&self) -> Test<KeyId> {
        Ok(self.idp.idp.ring().active_key()?)
    }

    fn attach(&self) -> Test {
        let idp = &self.idp.idp;
        idp.allow_interop(
            self.id()?,
            InteropAlg::EdDsa,
            self.eddsa.public_key().as_ref(),
        )?;
        idp.allow_interop(
            self.id()?,
            InteropAlg::Es256,
            self.es256.public_key().as_ref(),
        )?;
        Ok(())
    }

    fn claims(&self) -> TokenClaims {
        claims(subject(1), &self.session)
    }

    /// The hybrid token's claims under a header naming `alg`, unsigned.
    fn relabelled(&self, alg: &str) -> Test<Parts> {
        Ok(Parts {
            header: header(alg, self.id()?)?,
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
        self.idp.idp.verifier(policy, AUDIENCE).verify(token, NOW)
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
            assert_eq!(c.verify(policy, &token)?, c.claims(), "{policy:?}");
            assert_refused!(
                c.idp.idp.verifier(policy, AUDIENCE).verify(&token, EXPIRY),
                Error::Expired
            );
        }
        for policy in [
            TokenPolicy::HybridPqOnly,
            TokenPolicy::InteropAllowed(&[]),
            unlisted,
        ] {
            assert_refused!(c.verify(policy, &token), Error::AlgorithmRefused, policy);
        }
    }
    for policy in [TokenPolicy::HybridPqOnly, EVERY] {
        assert_eq!(
            c.verify(policy, &c.hybrid.token())?,
            c.claims(),
            "{policy:?}"
        );
    }
    Ok(())
}

/// The table `HybridSig.lean` proves of its model: rows are policies,
/// columns the hybrid, EdDSA and ES256 tokens.
#[test]
fn each_policy_lets_through_the_algorithms_the_lean_model_does() -> Test {
    let c = &Classical::new()?;
    c.attach()?;
    let tokens = [c.hybrid.token(), c.eddsa_token(&c.eddsa)?, c.es256_token()?];
    let policies = [
        TokenPolicy::HybridPqOnly,
        TokenPolicy::InteropAllowed(&[]),
        TokenPolicy::InteropAllowed(&[InteropAlg::EdDsa]),
        TokenPolicy::InteropAllowed(&[InteropAlg::Es256]),
        EVERY,
    ];
    let table: Vec<u8> = policies
        .iter()
        .flat_map(|&policy| {
            tokens
                .iter()
                .map(move |token| u8::from(c.verify(policy, token).is_ok()))
        })
        .collect();
    assert_eq!(table, lean_vector(HYBRID_SIG, "admissionVector")?);
    Ok(())
}

#[test]
fn opting_in_to_an_algorithm_admits_no_key_until_one_is_attached() -> Test {
    let c = Classical::new()?;
    for token in [c.eddsa_token(&c.eddsa)?, c.es256_token()?] {
        assert_refused!(c.verify(EVERY, &token), Error::AlgorithmRefused);
    }
    let (idp, id) = (&c.idp.idp, c.id()?);
    let half = c.recovered.public_key().as_ref();
    assert_refused!(
        idp.allow_interop(id, InteropAlg::EdDsa, half),
        Error::InteropKeyReused
    );
    assert_refused!(
        idp.allow_interop(id, InteropAlg::Es256, half),
        Error::KeyRejected { .. }
    );
    // Neither refusal attached anything.
    let token = c.eddsa_token(&c.recovered)?;
    assert_refused!(c.verify(EVERY, &token), Error::AlgorithmRefused);
    Ok(())
}

#[test]
fn a_recovered_ed25519_half_forges_nothing_under_any_policy() -> Test {
    let c = Classical::new()?;
    c.attach()?;
    let stripped = c.eddsa_token(&c.recovered)?;
    assert_refused!(
        c.verify(TokenPolicy::HybridPqOnly, &stripped),
        Error::AlgorithmRefused
    );
    assert_refused!(c.verify(EVERY, &stripped), Error::SignatureInvalid);

    let mut parts = c.relabelled("MLDSA65-Ed25519")?;
    let forged = c.recovered.sign(&parts.signed());
    parts.signature = [&[0; ML_DSA_65_SIGNATURE][..], forged.as_ref()].concat();
    for policy in [TokenPolicy::HybridPqOnly, EVERY] {
        assert_refused!(
            c.verify(policy, &parts.token()),
            Error::SignatureInvalid,
            policy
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
                assert_refused!(
                    c.verify(policy, &parts.token()),
                    Error::AlgorithmRefused,
                    (alg, policy)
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
                assert_refused!(c.verify(policy, &token), Error::MalformedToken);
            }
        }
    }
    Ok(())
}

#[test]
fn no_interop_key_may_be_the_ed25519_half_of_any_key_the_ring_trusts() -> Test {
    let c = Classical::new()?;
    let (idp, rotated_out) = (&c.idp.idp, c.id()?);
    assert_eq!(idp.rotate_signing_key()?, rotated_out);
    let active = idp.ring().active_key()?;
    let half = c.recovered.public_key().as_ref();
    // The half belongs to the key rotated out, not the one it would serve.
    assert_refused!(
        idp.allow_interop(active, InteropAlg::EdDsa, half),
        Error::InteropKeyReused
    );
    assert_refused!(
        idp.allow_interop(rotated_out, InteropAlg::EdDsa, half),
        Error::InteropKeyReused
    );
    let mut parts = c.relabelled("EdDSA")?;
    parts.header = header("EdDSA", active)?;
    parts.signature = c.recovered.sign(&parts.signed()).as_ref().to_vec();
    assert_refused!(c.verify(EVERY, &parts.token()), Error::AlgorithmRefused);
    Ok(())
}

#[test]
fn attached_interop_keys_outlive_a_reopen() -> Test {
    let c = Classical::new()?;
    c.attach()?;
    let (eddsa, es256) = (c.eddsa_token(&c.eddsa)?, c.es256_token()?);
    let claims = c.claims();
    let idp = c.idp.reopen()?;
    for token in [eddsa, es256] {
        let verified = idp.idp.verifier(EVERY, AUDIENCE).verify(&token, NOW)?;
        assert_eq!(verified, claims);
    }
    Ok(())
}
