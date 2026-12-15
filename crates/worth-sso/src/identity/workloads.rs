//! Workloads as principals of the identity home: registered with a public
//! credential, issued short tokens by RFC 7523 client credentials, bound
//! to PQ-mTLS certificates, delegated to by users, and revoked at once.
use super::{
    ledger::{end_all, ended, logouts, Ledger},
    records::{
        bytes, key, Family, Workload, WorkloadCert, DELEGATIONS, REVOKED_WORKLOAD, USED_ASSERTION,
    },
    sessions::{after, draw_family_id, family_id},
    watermark::WATERMARK_SCOPE,
    IdentityHome,
};
use crate::{
    assertion::UnverifiedAssertion,
    claims::{OnBehalfOf, TokenClaims, WorkloadClaims},
    codec::encode,
    workload::principal_key,
    CertFingerprint, Error, HybridVerifyingKey, WorkloadCredential, WorkloadKind,
    WorkloadRegistration, WorkloadSpec,
};
use std::collections::BTreeSet;
use worth_query_decl::BoundedString;
use worth_query_host::{Ability, Grant, GrantTarget, PurposeId, Rights, Timestamp, MAIN};

/// A workload's access token and its expiry.
// v2-guard: plain-data
#[derive(Debug)]
pub struct WorkloadToken {
    pub access: String,
    pub expires_at: Timestamp,
}

impl IdentityHome {
    /// Registers a workload as an active principal with its own session
    /// family. A [`WorkloadKind::Service`] may also read the revocation
    /// watermark. A name is registered once: even revoked, it is never
    /// registered again.
    pub fn register_workload(&self, spec: WorkloadSpec) -> Result<WorkloadRegistration, Error> {
        let principal_key = principal_key(&spec.name);
        let (ml_dsa_65, ed25519, certificate) = match &spec.credential {
            WorkloadCredential::HybridKey(key) => (
                Some(bytes(key.ml_dsa_65())?),
                Some(bytes(key.ed25519())?),
                None,
            ),
            WorkloadCredential::MtlsCertificate(print) => {
                (None, None, Some(bytes(&print.to_bytes())?))
            }
        };
        let ttl =
            u64::try_from(spec.max_token_ttl.as_micros()).map_err(|_| Error::WorkloadRefused)?;
        let audience = BoundedString::new(&*spec.audience).map_err(|_| Error::WorkloadRefused)?;
        let (name, family) = (bytes(spec.name.as_bytes())?, bytes(&draw_family_id()?)?);
        // The records first, so a name taken or revoked is refused before
        // the directory would reactivate its principal.
        self.act(|w| {
            let taken = w.read::<Workload>(&key(name.as_bytes())?)?.is_some()
                || w.spent(REVOKED_WORKLOAD, name.as_bytes())?;
            let bound = match &certificate {
                Some(print) => w.read::<WorkloadCert>(&key(print.as_bytes())?)?.is_some(),
                None => false,
            };
            if taken || bound {
                return Err(Error::WorkloadRefused);
            }
            let logout = logouts(&principal_key).count(w)?;
            w.put_record(Family {
                family: family.clone(),
                subject: bytes(&principal_key)?,
                generation: 0,
                refresh: bytes(&[0; 48])?,
                revoked: false,
                purpose: Some(spec.purpose.get()),
                audience: audience.clone(),
                logout,
                ttl,
                refresh_expires_at: Timestamp::from_unix_micros(i64::MAX),
            })?;
            if let Some(print) = &certificate {
                let (fingerprint, name) = (print.clone(), name.clone());
                w.put_record(WorkloadCert { fingerprint, name })?;
            }
            w.put_record(Workload {
                name: name.clone(),
                kind: spec.kind.code(),
                ml_dsa_65: ml_dsa_65.clone(),
                ed25519: ed25519.clone(),
                certificate: certificate.clone(),
                purpose: spec.purpose.get(),
                audience: audience.clone(),
                ttl,
                family: family.clone(),
                delegations: BTreeSet::new(),
                revoked: false,
            })?;
            Ok(())
        })?;
        let g = self.0.home.governance();
        let principal = g.register_principal(&principal_key)?;
        if spec.kind == WorkloadKind::Service {
            let grants = [
                (Ability::Enter, GrantTarget::Branch(MAIN), "enter"),
                (Ability::Read, GrantTarget::Scope(WATERMARK_SCOPE), "read"),
            ];
            for (ability, target, what) in grants {
                let id = g.grant_id(format!("worth.sso.watermark.{what}:{}", spec.name).as_bytes());
                g.grant(&Grant::allow(id, principal, Rights::of(&[ability]), target))?;
            }
        }
        // A revocation deactivates after it marks the record, so one that
        // raced this registration either deactivates after the
        // registration above or is seen here.
        if self.workload(&mut self.session()?, &spec.name)?.revoked {
            g.deactivate_principal(principal)?;
            return Err(Error::WorkloadRevoked);
        }
        Ok(WorkloadRegistration {
            name: spec.name,
            kind: spec.kind,
            principal_key,
            principal,
            purpose: spec.purpose,
        })
    }

    /// Revokes workload `name` for good: its own family and every
    /// delegation it holds end, the revocation epoch moves, and its
    /// principal is deactivated. Revoking it again changes nothing.
    pub fn revoke_workload(&self, name: &str) -> Result<(), Error> {
        let ended_ids = self.act(|w| {
            let now = self.now()?;
            let mut workload = self.workload(w, name)?;
            if workload.revoked {
                return Ok(Vec::new());
            }
            w.spend_nonce(REVOKED_WORKLOAD, name.as_bytes())?;
            let mut families = Vec::new();
            for id in std::iter::once(&workload.family).chain(&workload.delegations) {
                let family = w.read::<Family>(&key(id.as_bytes())?)?;
                let family = family.ok_or(Error::UnknownGrant)?;
                if !ended(w, &family)? {
                    families.push(family);
                }
            }
            let ids: Vec<[u8; 16]> = families.iter().map(family_id).collect();
            end_all(w, families, now)?;
            workload.revoked = true;
            w.put_record(workload)?;
            Ok(ids)
        })?;
        let g = self.0.home.governance();
        g.deactivate_principal(g.find_principal(&principal_key(name))?.0)?;
        for id in ended_ids {
            self.0.revocations.ended(id);
        }
        Ok(())
    }

    /// Delegates the user signed in as `user_family` to workload `name`
    /// until `until`, no later than that sign-in may rotate. The
    /// delegation ends when its subject signs out everywhere or the
    /// workload is revoked, and is refused while the subject is
    /// deactivated. Call it once the user has consented.
    pub fn delegate(
        &self,
        name: &str,
        user_family: [u8; 16],
        until: Timestamp,
    ) -> Result<[u8; 16], Error> {
        let id = draw_family_id()?;
        self.act(|w| {
            let now = self.now()?;
            let mut workload = self.workload(w, name)?;
            if workload.revoked {
                return Err(Error::WorkloadRevoked);
            }
            let user = w.read::<Family>(&key(&user_family)?)?;
            let user = user.ok_or(Error::UnknownGrant)?;
            self.require_active(user.subject.as_bytes())?;
            if ended(w, &user)? || now >= user.refresh_expires_at {
                return Err(Error::FamilyRevoked);
            }
            if until <= now || until > user.refresh_expires_at {
                return Err(Error::SessionRefused);
            }
            let mut standing = BTreeSet::new();
            for held in &workload.delegations {
                if let Some(family) = w.read::<Family>(&key(held.as_bytes())?)?
                    && now < family.refresh_expires_at
                    && !ended(w, &family)?
                {
                    standing.insert(held.clone());
                }
            }
            if standing.len() >= DELEGATIONS {
                return Err(Error::WorkloadRefused);
            }
            standing.insert(bytes(&id)?);
            let logout = logouts(user.subject.as_bytes()).count(w)?;
            w.put_record(Family {
                family: bytes(&id)?,
                subject: user.subject.clone(),
                generation: 0,
                refresh: bytes(&[0; 48])?,
                revoked: false,
                purpose: Some(workload.purpose),
                audience: workload.audience.clone(),
                logout,
                ttl: workload.ttl,
                refresh_expires_at: until,
            })?;
            workload.delegations = standing;
            w.put_record(workload)?;
            Ok(id)
        })
    }

    /// Exchanges a workload's client assertion, signed for
    /// `token_endpoint`, for an access token: RFC 7523 client credentials.
    /// With `delegation`, the id of a delegation the workload holds, the
    /// token acts for that delegation's user. The assertion's `jti` is
    /// spent with the token, so it is accepted once.
    pub fn workload_token(
        &self,
        assertion: &str,
        token_endpoint: &str,
        delegation: Option<[u8; 16]>,
    ) -> Result<WorkloadToken, Error> {
        let assertion = UnverifiedAssertion::parse(assertion)?;
        let client_id = assertion.issuer().to_owned();
        let client_id = client_id.as_str();
        let registered = self.workload(&mut self.session()?, client_id)?;
        let (Some(ml_dsa_65), Some(ed25519)) = (&registered.ml_dsa_65, &registered.ed25519) else {
            return Err(Error::ClientRefused);
        };
        let verifying = HybridVerifyingKey::new(ml_dsa_65.as_bytes(), ed25519.as_bytes())?;
        let jti = (assertion.verify(&verifying, client_id, token_endpoint, self.now()?)?).jti;
        let token_jti = draw_family_id()?;
        let used = [client_id.as_bytes(), &[0], &jti].concat();
        let claims = self.act(|w| {
            let now = self.now()?;
            let workload = self.workload(w, client_id)?;
            if workload.revoked {
                return Err(Error::WorkloadRevoked);
            }
            let principal = principal_key(client_id);
            self.require_active(&principal)?;
            if !w.spend_nonce(USED_ASSERTION, &used)? {
                return Err(Error::AssertionReplayed);
            }
            let id = match delegation {
                Some(id) if workload.delegations.contains(&bytes(&id)?) => bytes(&id)?,
                Some(_) => return Err(Error::FamilyRevoked),
                None => workload.family.clone(),
            };
            let family = w.read::<Family>(&key(id.as_bytes())?)?;
            let family = family.ok_or(Error::UnknownGrant)?;
            if ended(w, &family)? || now >= family.refresh_expires_at {
                return Err(Error::FamilyRevoked);
            }
            if delegation.is_some() {
                self.require_active(family.subject.as_bytes())?;
            }
            let on_behalf_of = delegation.map(|_| OnBehalfOf {
                subject: family.subject.as_bytes().into(),
                until: family.refresh_expires_at,
            });
            Ok(TokenClaims {
                principal_key: principal,
                purpose: Some(PurposeId::new(workload.purpose)),
                audience: workload.audience.as_str().into(),
                session_id: family_id(&family),
                sign_outs: family.logout,
                expires_at: after(now, workload.ttl)?.min(family.refresh_expires_at),
                workload: Some(WorkloadClaims {
                    workload_id: client_id.into(),
                    jti: token_jti,
                    on_behalf_of,
                }),
            })
        })?;
        Ok(WorkloadToken {
            access: encode(&self.0.ring, &claims)?,
            expires_at: claims.expires_at,
        })
    }

    /// The directory key of the active workload whose certificate is the
    /// verified leaf `der`: what the identity home's network service maps
    /// a PQ-mTLS peer to. `None` for any other certificate.
    pub fn workload_for_certificate(&self, der: &[u8]) -> Option<Vec<u8>> {
        let mut session = self.session().ok()?;
        let print = CertFingerprint::of(der).to_bytes();
        let bound = session.read::<WorkloadCert>(&key(&print).ok()?).ok()??;
        let name = std::str::from_utf8(bound.name.as_bytes()).ok()?;
        let workload = self.workload(&mut session, name).ok()?;
        let principal = principal_key(name);
        let standing = !workload.revoked && self.require_active(&principal).is_ok();
        standing.then(|| principal.into_vec())
    }

    /// Workload `name`, revoked when its revocation nonce is spent even if
    /// a restore rewound its record.
    fn workload(&self, ledger: &mut impl Ledger, name: &str) -> Result<Workload, Error> {
        let workload = ledger.read::<Workload>(&key(name.as_bytes())?)?;
        let mut workload = workload.ok_or(Error::ClientRefused)?;
        workload.revoked |= ledger.spent(REVOKED_WORKLOAD, name.as_bytes())?;
        Ok(workload)
    }
}
