//! The buyer's browser: it bootstraps with a recovery code, enrolls its
//! passkey, signs in for a PQ-hybrid session token, and answers step-up
//! challenges with a user-verified assertion over exactly the acceptance
//! it authorizes.
use worth_http::{WorthHttpServer, WorthProgram};
use worth_query_decl::{BoundedString, EntityId, WorthBinaryValue};
use worth_query_host::{action_intent, FreshAuthProof, GrantTarget, RawBytes};
use worth_query_ops::encode_column;
use worth_sso::{step_up_challenge, IdentityHome, StepUpAssertion, SubjectId};
use worth_workshop::{line_ref, AcceptPrice, StepUpIssuer};

use super::desk_world::Test;
use super::passkey_device::Device;
use super::sso_messages::{BrowserSession, CeremonyChallenge, NewPasskey, RecoveryRedeem};
use super::wire::{request, Loopback, Reply};

/// Anything a browser's requests reach the desk through.
pub trait Browser {
    fn exchange(&self, request: &[u8]) -> Test<Reply>;

    /// A POST of `body` with the browser's cookie, if any.
    fn post(&self, path: &str, cookie: Option<&str>, body: &[u8]) -> Test<Reply> {
        let cookie = cookie
            .map(|c| format!("Cookie: worth_sso={c}\r\n"))
            .unwrap_or_default();
        let headers = format!("Content-Type: application/octet-stream\r\n{cookie}");
        self.exchange(&request("POST", path, &headers, body))
    }

    /// A form POST, as an OAuth client sends one.
    fn form(&self, path: &str, body: &str) -> Test<Reply> {
        let headers = "Content-Type: application/x-www-form-urlencoded\r\n";
        self.exchange(&request("POST", path, headers, body.as_bytes()))
    }

    /// A GET carrying `token` as its bearer.
    fn get(&self, path: &str, token: &str) -> Test<Reply> {
        let headers = format!("Authorization: Bearer {token}\r\n");
        self.exchange(&request("GET", path, &headers, b""))
    }
}

impl<P: WorthProgram> Browser for WorthHttpServer<P> {
    fn exchange(&self, request: &[u8]) -> Test<Reply> {
        super::wire::exchange(self, request)
    }
}

impl Browser for Loopback {
    fn exchange(&self, request: &[u8]) -> Test<Reply> {
        self.send(request)
    }
}

pub fn binary<T: WorthBinaryValue>(value: &T) -> Test<Vec<u8>> {
    Ok(encode_column(value)?.into_vec())
}

fn inline(bytes: &[u8]) -> Test<RawBytes> {
    Ok(RawBytes::try_new(bytes.to_vec())?)
}

/// A signed-in buyer: its passkey, its browser's cookie and session token.
pub struct Buyer {
    pub subject: SubjectId,
    pub principal: EntityId,
    pub device: Device,
    pub cookie: String,
    pub token: String,
}

impl Buyer {
    /// Subject `subject` bootstraps with a recovery code `idp` issues,
    /// enrolls a P-256 passkey, and signs in with it through `door`.
    pub fn sign_in(
        door: &impl Browser,
        idp: &IdentityHome,
        subject: SubjectId,
        principal: EntityId,
    ) -> Test<Self> {
        idp.register_subject(subject)?;
        let codes = idp.issue_recovery_codes(subject, 1)?;
        let code = codes.first().ok_or("one code")?.to_wire();
        let redeem = RecoveryRedeem {
            code: BoundedString::new(code.as_str())?,
        };
        let cookie = door
            .post("/auth/recovery/redeem", None, &binary(&redeem)?)?
            .cookie()?;
        let mut device = Device::p256(1)?;
        let begun = door.post("/auth/passkey/register/begin", Some(&cookie), b"")?;
        let (object, client_data) = device.create(&begun.decode::<CeremonyChallenge>()?.challenge);
        let created = NewPasskey {
            attestation_object: inline(&object)?,
            client_data_json: inline(&client_data)?,
        };
        let enrolled = door.post(
            "/auth/passkey/register/finish",
            Some(&cookie),
            &binary(&created)?,
        )?;
        if enrolled.status != 204 {
            return Err(format!("enrolment answered {}", enrolled.status).into());
        }
        let challenge = door
            .post("/auth/passkey/login/begin", None, b"")?
            .decode::<CeremonyChallenge>()?;
        let signed = door.post(
            "/auth/passkey/login/finish",
            None,
            &binary(&device.get(&challenge.challenge)?)?,
        )?;
        let session: BrowserSession = signed.decode()?;
        Ok(Self {
            subject,
            principal,
            cookie: signed.cookie()?,
            token: session.access_token.as_str().to_owned(),
            device,
        })
    }

    /// A step-up proof for accepting a price on line `line` of order
    /// `number`: a nonce `door` draws, the passkey's user-verified answer
    /// over the acceptance's intent and coverage, proven by `issuer`.
    pub fn step_up(
        &mut self,
        door: &impl Browser,
        issuer: &StepUpIssuer,
        (number, line): (u64, u64),
        price: i64,
    ) -> Test<FreshAuthProof> {
        let (assertion, intent, target) = self.assertion(door, (number, line), price)?;
        let proof = assertion.prove(issuer, self.principal, intent, [target]);
        Ok(proof.ok_or("the step-up proves nothing")?)
    }

    pub fn assertion(
        &mut self,
        door: &impl Browser,
        (number, line): (u64, u64),
        price: i64,
    ) -> Test<(StepUpAssertion, worth_query_host::IntentDigest, GrantTarget)> {
        let begun = door.post("/auth/stepup/begin", Some(&self.cookie), b"")?;
        let nonce = begun.decode::<CeremonyChallenge>()?.challenge;
        let target = line_ref(number, line)?.id();
        let intent = action_intent(
            self.principal,
            AcceptPrice {
                line: line_ref(number, line)?,
                price,
            },
        )?;
        let coverage = [GrantTarget::Entity(target)];
        let challenge =
            step_up_challenge(&self.subject.principal_key(), &intent, &coverage, &nonce);
        let assertion = StepUpAssertion::new(nonce, self.device.get(&challenge)?);
        Ok((assertion, intent, GrantTarget::Entity(target)))
    }
}
