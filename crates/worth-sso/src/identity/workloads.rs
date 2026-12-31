//! Workloads as principals of the identity home: registered with a public
//! credential, issued short tokens by RFC 7523 client credentials, bound
//! to PQ-mTLS certificates, delegated to by users, and revoked at once.
use super::{
    ledger::{end_all, ended, logouts, Ledger, Writer},
    program::{IdentityStore, Record},
    provisioning::propagate,
    records::{
        bytes, key, Family, Workload, WorkloadCert, DELEGATIONS, REVOKED_WORKLOAD, USED_ASSERTION,
    },
    revocation::Login,
    roster::enlist,
    sessions::{after, draw_family_id, family_id},
    subjects::require_active,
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
use worth_http::AuthenticatedCaller;
use worth_query_decl::{Ability, BoundedString, PurposeId, Rights, Timestamp};
use worth_query_host::{Draft, Grant, GrantTarget, MAIN};
use worth_query_ops::OpsDraftAdvancedExt;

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
        self.enroll(spec, false)
    }

    /// Registers `spec` as [`Self::register_workload`] does, or answers the
    /// registration of a workload already registered exactly as `spec`
    /// says, so a caller cut off after registering can call it again.
    /// Refused with [`Error::WorkloadRevoked`] once the name was revoked,
    /// and with [`Error::WorkloadRefused`] for a name registered otherwise.
    pub fn enroll_workload(&self, spec: WorkloadSpec) -> Result<WorkloadRegistration, Error> {
        self.enroll(spec, true)
    }

    fn enroll(&self, spec: WorkloadSpec, adopt: bool) -> Result<WorkloadRegistration, Error> {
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
            Timestamp::whole_micros(spec.max_token_ttl).map_err(|_| Error::WorkloadRefused)?;
        let audience = BoundedString::new(&*spec.audience).map_err(|_| Error::WorkloadRefused)?;
        let (name, family) = (bytes(spec.name.as_bytes())?, bytes(&draw_family_id()?)?);
        // The records, the principal and its grants land together, so a
        // name taken or revoked is refused before anything is registered.
        let (principal, _) = self.0.home.govern(|g| {
            let revoked = g.spent(REVOKED_WORKLOAD, name.as_bytes())?;
            let held = g.read::<Workload>(&key(name.as_bytes())?)?;
            if adopt && revoked {
                return Err(Error::WorkloadRevoked);
            }
            if let Some(held) = held.as_ref().filter(|_| adopt) {
                let same = held.kind == spec.kind.code()
                    && (&held.ml_dsa_65, &held.ed25519, &held.certificate)
                        == (&ml_dsa_65, &ed25519, &certificate)
                    && (held.purpose, held.ttl) == (spec.purpose.get(), ttl)
                    && held.audience == audience;
                return match same {
                    true => Ok(g.principal_id(&principal_key)),
                    false => Err(Error::WorkloadRefused),
                };
            }
            let taken = held.is_some() || revoked;
            let bound = match &certificate {
                Some(print) => g.read::<WorkloadCert>(&key(print.as_bytes())?)?.is_some(),
                None => false,
            };
            if taken || bound {
                return Err(Error::WorkloadRefused);
            }
            let logout = logouts(&principal_key).count(g)?;
            g.put(Family {
                family: family.clone(),
                subject: bytes(&principal_key)?,
                generation: 0,
                refresh: bytes(&[0; 48])?,
                purpose: Some(spec.purpose.get()),
                audience: audience.clone(),
                logout,
                ttl,
                refresh_expires_at: Timestamp::from_unix_micros(i64::MAX),
            })?;
            if let Some(print) = &certificate {
                let (fingerprint, name) = (print.clone(), name.clone());
                g.put(WorkloadCert { fingerprint, name })?;
            }
            g.put(Workload {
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
            })?;
            let principal = g.set_principal(&principal_key, true)?;
            if spec.kind == WorkloadKind::Service {
                let grants = [
                    (Ability::Enter, GrantTarget::Branch(MAIN), "enter"),
                    (Ability::Read, GrantTarget::Scope(WATERMARK_SCOPE), "read"),
                ];
                for (ability, target, what) in grants {
                    let label = format!("worth.sso.watermark.{what}:{}", spec.name);
                    let id = worth_query_host::grant_named(label.as_bytes());
                    g.grant(&Grant::allow(id, principal, Rights::of(&[ability]), target))?;
                }
            }
            Ok(principal)
        })?;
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
    /// principal is deactivated: every bound application suspends it, and
    /// every one bound later does too. Revoking it again changes nothing.
    pub fn revoke_workload(&self, name: &str) -> Result<(), Error> {
        let mut apps = self.applications()?;
        self.0
            .home
            .govern(|g| {
                let now = g.now()?;
                let workload = self.workload(g, name)?;
                if !g.spend(REVOKED_WORKLOAD, name.as_bytes())? {
                    return Ok(());
                }
                let mut families = Vec::new();
                for id in std::iter::once(&workload.family).chain(&workload.delegations) {
                    let family = g.read::<Family>(&key(id.as_bytes())?)?;
                    let family = family.ok_or(Error::UnknownGrant)?;
                    if !ended(g, &family)? {
                        families.push(family);
                    }
                }
                end_all(g, &families, now)?;
                let principal_key = principal_key(name);
                enlist(g, &principal_key)?;
                g.set_principal(&principal_key, false)?;
                propagate(&mut apps, &principal_key, false)
            })
            .map(|(answer, _)| answer)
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
            let mut workload = self.standing_workload(w, name)?;
            let user = w.read::<Family>(&key(&user_family)?)?;
            let user = user.ok_or(Error::UnknownGrant)?;
            if !Login::Held(&user).stands(w, now, registered_active)? {
                return Err(Error::FamilyRevoked);
            }
            if until <= now || until > user.refresh_expires_at {
                return Err(Error::SessionRefused);
            }
            let mut standing = BTreeSet::new();
            for held in &workload.delegations {
                if let Some(family) = w.read::<Family>(&key(held.as_bytes())?)?
                    && Login::Held(&family).stands(w, now, |_, _| Ok(true))?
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
            let workload = self.standing_workload(w, client_id)?;
            let principal = principal_key(client_id);
            require_active(w, &principal)?;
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
            if !Login::Held(&family).stands(w, now, registered_active)? {
                return Err(Error::FamilyRevoked);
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

    /// The caller a PQ-mTLS peer presenting the verified leaf `der` is: the
    /// workload that certificate is registered to, for its purpose and
    /// under its own session family, as its bearer token would name it.
    /// `None` for any other certificate, and once that family ended.
    pub fn workload_for_certificate(&self, der: &[u8]) -> Option<AuthenticatedCaller> {
        let mut session = self.session().ok()?;
        let print = CertFingerprint::of(der).to_bytes();
        let bound = session.read::<WorkloadCert>(&key(&print).ok()?).ok()??;
        let name = std::str::from_utf8(bound.name.as_bytes()).ok()?;
        let workload = self.standing_workload(&mut session, name).ok()?;
        let family = key(workload.family.as_bytes()).ok()?;
        let family = session.read::<Family>(&family).ok()??;
        let now = self.now().ok()?;
        let stands = Login::Held(&family).stands(&mut session, now, |_, key| self.is_active(key));
        stands.ok()?.then(|| AuthenticatedCaller {
            principal_key: principal_key(name),
            purpose: Some(PurposeId::new(workload.purpose)),
            session_id: Some(family_id(&family)),
            expires_at: Some(family.refresh_expires_at),
            standing: None,
        })
    }

    /// Workload `name`, whether or not it was revoked.
    fn workload(&self, ledger: &mut impl Ledger, name: &str) -> Result<Workload, Error> {
        let workload = ledger.read::<Workload>(&key(name.as_bytes())?)?;
        workload.ok_or(Error::ClientRefused)
    }

    /// Workload `name`, refused once its revocation nonce is spent, which
    /// a restore re-applies even when it rewinds the record.
    fn standing_workload(&self, ledger: &mut impl Ledger, name: &str) -> Result<Workload, Error> {
        let workload = self.workload(ledger, name)?;
        if ledger.spent(REVOKED_WORKLOAD, name.as_bytes())? {
            return Err(Error::WorkloadRevoked);
        }
        Ok(workload)
    }
}

/// Refuses a principal that is not active with its own reason, and joins
/// its standing to the attempt's reads.
fn registered_active(
    w: &mut Draft<'_, IdentityStore, Record>,
    principal_key: &[u8],
) -> Result<bool, Error> {
    require_active(w, principal_key).map(|()| true)
}
