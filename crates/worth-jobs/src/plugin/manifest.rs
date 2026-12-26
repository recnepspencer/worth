//! A plugin's manifest: who it is, the key it signs with, the one purpose
//! it acts for, the least rights it is granted, the effect lanes it serves,
//! the webhook providers it owns and where its results land. A manifest
//! exists only validated: [`PluginManifest::new`] and
//! [`PluginManifest::verify_pq`] are its only doors, and both refuse an
//! unsafe id, a duplicate lane, provider or grant target, a right that
//! administers a branch, and, for a staged plugin, any right to write
//! `MAIN`. Its canonical bytes are what a publisher signs, under ML-DSA-65
//! and Ed25519 together, and what the home keeps.
use worth_query_host::{Ability, Derivation, Domain, GrantTarget, PurposeId, Rights, MAIN};
use worth_sso::{HybridSigningKey, HybridVerifyingKey};
use worth_value::{decode_admitted, encode_column, InlineBytes};

use super::codec::{budget, spec, wire, Signed, Wire};
use super::section::{PluginSection, SectionSchema};
use crate::intake_records::staging_valid;
use crate::record::encode_target;
use crate::{AdmissionMode, Error};

/// Separates a manifest's signature from every other use of a key.
const MANIFEST_DOMAIN: &[u8] = b"worth.jobs.plugin_manifest.v2\0";
/// The most bytes a manifest's canonical encoding may take.
pub(crate) const MAX_MANIFEST: usize = 8 * 1024;
pub(super) const MAX_ID: usize = 48;
pub(super) const MAX_PROVIDER: usize = 64;
const MAX_GRANTS: usize = 32;
const MAX_LANES: usize = 64;
const MAX_WEBHOOKS: usize = 16;

/// Rights no plugin holds anywhere: each administers a branch, lands or
/// approves a merge, or escapes the plugin's own data.
const ADMIN: [Ability; 6] = [
    Ability::Merge,
    Ability::Approve,
    Ability::Fork,
    Ability::Protect,
    Ability::BreakGlass,
    Ability::Delete,
];
/// Rights a staged plugin never holds on `MAIN`.
const WRITES_MAIN: [Ability; 2] = [Ability::Commit, Ability::Write];

/// A plugin's id: 1 to 48 bytes of lowercase letters, digits, `.`, `_`
/// and `-`. Its workload in the identity home is named by a digest of
/// the home's id and this one.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PluginId(Box<str>);

impl PluginId {
    pub fn new(id: &str) -> Result<Self, Error> {
        let safe = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b);
        match (1..=MAX_ID).contains(&id.len()) && id.bytes().all(safe) {
            true => Ok(Self(id.into())),
            false => Err(Error::ManifestRefused),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One grant a plugin holds: `rights` on `target`, bound to its purpose.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GrantSpec {
    pub rights: Rights,
    pub target: GrantTarget,
}

/// One webhook provider a plugin owns, and the lane its admissions run on.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WebhookRouteSpec {
    pub provider: String,
    pub destination: u64,
    pub operation: u64,
}

/// Where a plugin's results land, as its manifest declares it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PluginAdmission {
    Direct,
    /// On intake branches under `branch_prefix`, as a
    /// [`StagingPolicy`](crate::StagingPolicy) with the same fields.
    StagingBranch {
        branch_prefix: String,
        max_open_branches: u16,
        require_quorum: bool,
    },
}

impl PluginAdmission {
    /// The declaration of `mode`.
    pub fn of(mode: AdmissionMode) -> Self {
        match mode {
            AdmissionMode::Direct => Self::Direct,
            AdmissionMode::StagingBranch(p) => Self::StagingBranch {
                branch_prefix: p.branch_prefix.into(),
                max_open_branches: p.max_open_branches,
                require_quorum: p.require_quorum,
            },
        }
    }

    pub fn is_staged(&self) -> bool {
        matches!(self, Self::StagingBranch { .. })
    }
}

/// What a manifest declares, before it is validated.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct PluginManifestSpec {
    /// Positive and strictly increasing within a plugin id.
    pub version: u64,
    /// Up to 16 distinct keys, sorted before signing.
    pub sections: Vec<PluginSection>,
    pub plugin_id: String,
    pub verifying_key: HybridVerifyingKey,
    pub purpose: PurposeId,
    pub grants: Vec<GrantSpec>,
    /// The `(destination, operation)` lanes whose jobs it serves.
    pub effects: Vec<(u64, u64)>,
    pub webhooks: Vec<WebhookRouteSpec>,
    pub admission: PluginAdmission,
}

/// A validated manifest and its canonical bytes.
#[derive(Clone, Debug)]
pub struct PluginManifest {
    id: PluginId,
    spec: PluginManifestSpec,
    body: Vec<u8>,
}

/// Canonical declaration with publisher evidence from verification or the
/// installed governance record. There is no mutable access to the declaration.
#[derive(Clone, Debug)]
pub struct VerifiedPluginManifest {
    pub(super) manifest: PluginManifest,
    pub(super) publisher: [u8; 32],
    pub(super) signature: Vec<u8>,
}

impl std::ops::Deref for VerifiedPluginManifest {
    type Target = PluginManifest;

    fn deref(&self) -> &Self::Target {
        &self.manifest
    }
}

impl VerifiedPluginManifest {
    /// Extensions checked against the host schemas at verification.
    pub fn sections(&self) -> &[PluginSection] {
        &self.manifest.spec.sections
    }

    /// Original signed envelope retained for independent audit.
    pub fn signed_bytes(&self) -> Result<Vec<u8>, Error> {
        self.manifest.envelope(self.signature.clone())
    }
}

impl PluginManifest {
    /// Validates `spec`: refused with [`Error::ManifestRefused`] for an
    /// unsafe id, provider or staging policy, a duplicate lane, provider or
    /// grant target, an empty grant, a branch's right on a scope or entity
    /// or too many entries, and with
    /// [`Error::PluginOverPrivileged`] for a right that administers a
    /// branch, or a staged plugin's right to commit or write on `MAIN`.
    pub fn new(mut spec: PluginManifestSpec) -> Result<Self, Error> {
        PluginSection::canonicalize(&mut spec.sections)?;
        let id = PluginId::new(&spec.plugin_id)?;
        let distinct = |n: usize, mut keys: Vec<Vec<u8>>| {
            keys.sort();
            keys.dedup();
            keys.len() == n
        };
        let grants = spec
            .grants
            .iter()
            .map(|g| encode_target(g.target))
            .collect();
        let lanes = spec.effects.iter().map(|&(d, o)| lane(d, o)).collect();
        let providers = spec
            .webhooks
            .iter()
            .map(|w| w.provider.clone().into_bytes());
        let valid = spec.version > 0
            && spec.grants.len() <= MAX_GRANTS
            && spec.effects.len() <= MAX_LANES
            && spec.webhooks.len() <= MAX_WEBHOOKS
            && distinct(spec.grants.len(), grants)
            && distinct(spec.effects.len(), lanes)
            && distinct(spec.webhooks.len(), providers.collect())
            && spec.webhooks.iter().all(|w| provider_valid(&w.provider))
            && spec.grants.iter().all(|g| !g.rights.is_empty())
            && spec.grants.iter().all(|g| {
                let branch = matches!(g.target, GrantTarget::Branch(_));
                branch || g.rights.intersect(Rights::BRANCH_LIFECYCLE).is_empty()
            })
            && match &spec.admission {
                PluginAdmission::Direct => true,
                PluginAdmission::StagingBranch {
                    branch_prefix,
                    max_open_branches,
                    ..
                } => staging_valid(branch_prefix, *max_open_branches),
            };
        if !valid {
            return Err(Error::ManifestRefused);
        }
        let staged = spec.admission.is_staged();
        if spec.grants.iter().any(|g| escalates(g, staged)) {
            return Err(Error::PluginOverPrivileged);
        }
        let body = encode_column(&wire(&spec)?)?.into_vec();
        if body.len() > MAX_MANIFEST {
            return Err(Error::ManifestRefused);
        }
        Ok(Self { id, spec, body })
    }

    /// The manifest's canonical bytes, signed by `publisher` in the
    /// manifest domain: what [`Self::verify_pq`] accepts.
    pub fn sign_pq(&self, publisher: &HybridSigningKey) -> Result<Vec<u8>, Error> {
        let signature = publisher.sign_in_domain(MANIFEST_DOMAIN, &self.body)?;
        self.envelope(signature)
    }

    fn envelope(&self, signature: Vec<u8>) -> Result<Vec<u8>, Error> {
        let signed = Signed {
            manifest: InlineBytes::try_new(self.body.clone())?,
            signature: InlineBytes::try_new(signature)?,
        };
        Ok(encode_column(&signed)?.into_vec())
    }

    /// The manifest `signed` carries, once both halves of `trust_root`'s
    /// signature verify over its exact bytes, they decode within a bounded
    /// budget, and it validates as [`Self::new`] decides. Every refusal of
    /// the signature or encoding reads alike. Every section requires exactly
    /// one matching host schema. The workload cannot be its own publisher.
    pub fn verify_pq(
        signed: &[u8],
        trust_root: &HybridVerifyingKey,
        schemas: &[SectionSchema<'_>],
    ) -> Result<VerifiedPluginManifest, Error> {
        let refused = |_| Error::ManifestRefused;
        let signed = decode_admitted::<Signed>(signed, budget()).map_err(refused)?;
        let body = signed.manifest.as_bytes();
        trust_root
            .verify_in_domain(MANIFEST_DOMAIN, body, signed.signature.as_bytes())
            .map_err(|_| Error::ManifestRefused)?;
        let manifest = Self::decode(body)?;
        if trust_root.key_id() == manifest.verifying_key().key_id() {
            return Err(Error::ManifestRefused);
        }
        for section in &manifest.spec.sections {
            section.admit(schemas)?;
        }
        Ok(VerifiedPluginManifest {
            manifest,
            publisher: trust_root.key_id().to_bytes(),
            signature: signed.signature.as_bytes().to_vec(),
        })
    }

    /// The manifest whose canonical bytes are `body`, validated again.
    pub(crate) fn decode(body: &[u8]) -> Result<Self, Error> {
        let refused = |_| Error::ManifestRefused;
        let wire = decode_admitted::<Wire>(body, budget()).map_err(refused)?;
        let manifest = Self::new(spec(wire)?)?;
        match manifest.body == body {
            true => Ok(manifest),
            false => Err(Error::ManifestRefused),
        }
    }

    pub fn version(&self) -> u64 {
        self.spec.version
    }

    pub fn plugin_id(&self) -> &PluginId {
        &self.id
    }

    pub fn verifying_key(&self) -> &HybridVerifyingKey {
        &self.spec.verifying_key
    }

    pub fn purpose(&self) -> PurposeId {
        self.spec.purpose
    }

    pub fn grants(&self) -> &[GrantSpec] {
        &self.spec.grants
    }

    pub fn effects(&self) -> &[(u64, u64)] {
        &self.spec.effects
    }

    pub fn webhooks(&self) -> &[WebhookRouteSpec] {
        &self.spec.webhooks
    }

    pub fn admission(&self) -> &PluginAdmission {
        &self.spec.admission
    }

    /// The manifest's canonical bytes.
    pub fn to_bytes(&self) -> &[u8] {
        &self.body
    }

    /// The digest of its canonical bytes: two manifests are the same
    /// manifest exactly when their digests are equal.
    pub fn digest(&self) -> [u8; 32] {
        Derivation::new(Domain::Effect)
            .fixed(b"worth.jobs.plugin\0")
            .fixed(&self.body)
            .finish()
    }
}

/// Whether `grant` holds a right no plugin may, or, for a staged one, a
/// right to commit or write on `MAIN`.
pub(crate) fn escalates(grant: &GrantSpec, staged: bool) -> bool {
    let on_main = grant.target == GrantTarget::Branch(MAIN);
    ADMIN.iter().any(|&a| grant.rights.contains(a))
        || (staged && on_main && WRITES_MAIN.iter().any(|&a| grant.rights.contains(a)))
}

fn provider_valid(provider: &str) -> bool {
    let safe = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_');
    (1..=MAX_PROVIDER).contains(&provider.len()) && provider.bytes().all(safe)
}

fn lane(destination: u64, operation: u64) -> Vec<u8> {
    [destination.to_le_bytes(), operation.to_le_bytes()].concat()
}
