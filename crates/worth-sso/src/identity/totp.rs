//! Time-based one-time passwords (RFC 6238): six digits every 30 seconds
//! of the home's clock. The seed is sealed under the home's custody, each
//! time step is accepted once, and ten failures in an hour refuse the
//! subject until the next.
use super::{
    ledger::Chain,
    passkeys::random,
    records::{bytes, key, TotpSeed, USED_TOTP_STEP},
    subjects::require_active,
    IdentityHome, SubjectId,
};
use crate::{wire::form, Error};
use aws_lc_rs::{
    constant_time::verify_slices_are_equal,
    hmac::{self, HMAC_SHA1_FOR_LEGACY_USE_ONLY, HMAC_SHA256},
};
use worth_query_decl::lowering::TableId;
use worth_query_decl::EntityId;
use worth_query_ops::OpsDraftAdvancedExt;
use worth_value::{reveal_secret, seal_secret, SecretBinding, SecretInput};
use zeroize::Zeroizing;

const STEP_MICROS: i64 = 30_000_000;
const HOUR_MICROS: i64 = 3_600_000_000;
const FAILURES_PER_HOUR: u64 = 10;
const SEALED_SEED: EntityId = EntityId::new(TableId::new(0), 0, 1);

/// The HMAC a TOTP seed is used with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TotpAlg {
    /// What most authenticator apps assume.
    Sha1,
    Sha256,
}

/// A new seed, to show the subject once: as base32 text, or as an
/// `otpauth://` URI for a QR code.
// v2-guard: plain-data
pub struct TotpEnrollment {
    pub secret: Zeroizing<String>,
    pub uri: Zeroizing<String>,
}

impl IdentityHome {
    fn totp_binding<'a>(&'a self, principal_key: &'a str) -> SecretBinding<'a> {
        SecretBinding {
            home: self.0.custody.home,
            entity: SEALED_SEED,
            aspect: "worth.sso.totp",
            field: principal_key,
            scope: &self.0.custody.scope,
        }
    }

    /// Gives `subject` a new TOTP seed, replacing any it had.
    pub fn enroll_totp(
        &self,
        subject: SubjectId,
        alg: TotpAlg,
        issuer: &str,
    ) -> Result<TotpEnrollment, Error> {
        let seed = Zeroizing::new(random::<32>()?);
        let principal_key = subject.principal_key();
        let field = std::str::from_utf8(&principal_key).map_err(|_| Error::ClaimsRefused)?;
        let input = SecretInput::new(&*seed)?;
        let sealed = seal_secret(&*self.0.custody.provider, self.totp_binding(field), &input)?;
        self.act(|w| {
            require_active(w, &principal_key)?;
            Ok(w.put_record(TotpSeed {
                subject: bytes(&principal_key)?,
                seed: sealed.clone(),
                algorithm: u8::from(alg == TotpAlg::Sha256),
            })?)
        })?;
        let secret = Zeroizing::new(base32(&*seed));
        let name = if alg == TotpAlg::Sha1 {
            "SHA1"
        } else {
            "SHA256"
        };
        let issuer = form::encode(issuer);
        let uri = format!(
            "otpauth://totp/{issuer}?secret={}&issuer={issuer}&algorithm={name}&digits=6&period=30",
            *secret
        );
        Ok(TotpEnrollment {
            secret,
            uri: Zeroizing::new(uri),
        })
    }

    /// Accepts `code` for `subject` once, in its time step or the one
    /// before. A wrong or replayed code counts against the hour's ten.
    pub fn verify_totp(&self, subject: SubjectId, code: &str) -> Result<(), Error> {
        let principal_key = subject.principal_key();
        let field = std::str::from_utf8(&principal_key).map_err(|_| Error::ClaimsRefused)?;
        let accepted = self.act(|w| {
            let stored = w.record::<TotpSeed>(&key(&principal_key)?)?;
            let stored = stored.ok_or(Error::CredentialRefused)?;
            let now = self.now()?.unix_micros();
            let hour = [&*principal_key, &(now / HOUR_MICROS).to_be_bytes()].concat();
            let failures = Chain::new("worth.sso.totp-failures", &hour);
            if failures.count(w)? >= FAILURES_PER_HOUR {
                return Err(Error::TooManyAttempts);
            }
            let binding = self.totp_binding(field);
            let seed = reveal_secret::<[u8; 32]>(&*self.0.custody.provider, binding, &stored.seed)?;
            let alg = if stored.algorithm == 1 {
                &HMAC_SHA256
            } else {
                &HMAC_SHA1_FOR_LEGACY_USE_ONLY
            };
            let seed = hmac::Key::new(*alg, seed.expose());
            let step = now / STEP_MICROS;
            let matched = [step, step - 1].into_iter().find(|step| {
                verify_slices_are_equal(hotp(&seed, *step).as_bytes(), code.as_bytes()).is_ok()
            });
            let spent = [&*principal_key, &matched.unwrap_or_default().to_be_bytes()].concat();
            if matched.is_some() && w.spend_nonce(USED_TOTP_STEP, &spent)? {
                require_active(w, &principal_key)?;
                return Ok(true);
            }
            failures.bump(w)?;
            Ok(false)
        })?;
        accepted.then_some(()).ok_or(Error::CredentialRefused)
    }
}

/// RFC 4226's six-digit code for counter `step`.
fn hotp(seed: &hmac::Key, step: i64) -> String {
    let mac = hmac::sign(seed, &step.to_be_bytes());
    let mac = mac.as_ref();
    let at = usize::from(mac.last().copied().unwrap_or_default() & 0x0f);
    let word: [u8; 4] = mac
        .get(at..at + 4)
        .and_then(|w| w.try_into().ok())
        .unwrap_or_default();
    format!(
        "{:06}",
        (u32::from_be_bytes(word) & 0x7fff_ffff) % 1_000_000
    )
}

/// RFC 4648 base32, unpadded, as authenticator apps read seeds.
fn base32(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let (mut out, mut buffer, mut bits) = (String::new(), 0u32, 0u32);
    for byte in bytes {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let index = usize::try_from((buffer >> bits) & 31).unwrap_or_default();
            out.extend(ALPHABET.get(index).map(|c| char::from(*c)));
        }
    }
    if bits > 0 {
        let index = usize::try_from((buffer << (5 - bits)) & 31).unwrap_or_default();
        out.extend(ALPHABET.get(index).map(|c| char::from(*c)));
    }
    out
}
