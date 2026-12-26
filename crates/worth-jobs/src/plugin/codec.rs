//! A manifest's canonical encoding: rights as the built-in bit set and the
//! ascending digests of their domain abilities, targets as the job records
//! encode them, text bounded, and the signed envelope a publisher hands
//! out.
use worth_query_decl::{BoundedString, WorthBinaryValue};
use worth_query_host::{PurposeId, Rights};
use worth_sso::HybridVerifyingKey;
use worth_value::{DecodeBudget, InlineBytes};

use super::manifest::{
    GrantSpec, PluginAdmission, PluginManifestSpec, WebhookRouteSpec, MAX_ID, MAX_MANIFEST,
    MAX_PROVIDER,
};
use crate::record::{decode_target, encode_target};
use crate::Error;

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.jobs.plugin_grant")]
struct WireGrant {
    builtin: u16,
    domain: Vec<u64>,
    target: InlineBytes,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.jobs.plugin_webhook")]
struct WireWebhook {
    provider: BoundedString<MAX_PROVIDER>,
    destination: u64,
    operation: u64,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.jobs.plugin_staging")]
struct WireStaging {
    branch_prefix: BoundedString<MAX_ID>,
    max_open_branches: u16,
    require_quorum: bool,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.jobs.plugin_manifest")]
pub(super) struct Wire {
    version: u64,
    sections: Vec<super::section::PluginSection>,
    plugin_id: BoundedString<MAX_ID>,
    ml_dsa_65: InlineBytes,
    ed25519: InlineBytes,
    purpose: u32,
    grants: Vec<WireGrant>,
    effects: Vec<(u64, u64)>,
    webhooks: Vec<WireWebhook>,
    staging: Option<WireStaging>,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.jobs.signed_plugin_manifest")]
pub(super) struct Signed {
    pub(super) manifest: InlineBytes,
    pub(super) signature: InlineBytes,
}

pub(super) fn budget() -> DecodeBudget {
    DecodeBudget::new(MAX_MANIFEST * 2, 8, 1024)
}

pub(super) fn wire(spec: &PluginManifestSpec) -> Result<Wire, Error> {
    let grant = |g: &GrantSpec| -> Result<WireGrant, Error> {
        let target = InlineBytes::try_new(encode_target(g.target))?;
        Ok(WireGrant {
            builtin: g.rights.builtin_bits(),
            domain: g.rights.domain().iter().map(|id| id.get()).collect(),
            target,
        })
    };
    let webhook = |w: &WebhookRouteSpec| -> Result<WireWebhook, Error> {
        Ok(WireWebhook {
            provider: bounded(&w.provider)?,
            destination: w.destination,
            operation: w.operation,
        })
    };
    let staging = match &spec.admission {
        PluginAdmission::Direct => None,
        PluginAdmission::StagingBranch {
            branch_prefix,
            max_open_branches,
            require_quorum,
        } => Some(WireStaging {
            branch_prefix: bounded(branch_prefix)?,
            max_open_branches: *max_open_branches,
            require_quorum: *require_quorum,
        }),
    };
    Ok(Wire {
        version: spec.version,
        sections: spec.sections.clone(),
        plugin_id: bounded(&spec.plugin_id)?,
        ml_dsa_65: InlineBytes::try_new(spec.verifying_key.ml_dsa_65().to_vec())?,
        ed25519: InlineBytes::try_new(spec.verifying_key.ed25519().to_vec())?,
        purpose: spec.purpose.get(),
        grants: spec.grants.iter().map(grant).collect::<Result<_, _>>()?,
        effects: spec.effects.clone(),
        webhooks: spec
            .webhooks
            .iter()
            .map(webhook)
            .collect::<Result<_, _>>()?,
        staging,
    })
}

pub(super) fn spec(wire: Wire) -> Result<PluginManifestSpec, Error> {
    let refused = |_| Error::ManifestRefused;
    let key = HybridVerifyingKey::new(wire.ml_dsa_65.as_bytes(), wire.ed25519.as_bytes());
    let grant = |g: WireGrant| -> Result<GrantSpec, Error> {
        Ok(GrantSpec {
            // A right this build cannot hold whole refuses the manifest.
            rights: Rights::from_stored(u64::from(g.builtin), g.domain)
                .ok_or(Error::ManifestRefused)?,
            target: decode_target(g.target.as_bytes()).map_err(refused)?,
        })
    };
    let webhook = |w: WireWebhook| WebhookRouteSpec {
        provider: w.provider.as_str().into(),
        destination: w.destination,
        operation: w.operation,
    };
    let admission = match wire.staging {
        None => PluginAdmission::Direct,
        Some(s) => PluginAdmission::StagingBranch {
            branch_prefix: s.branch_prefix.as_str().into(),
            max_open_branches: s.max_open_branches,
            require_quorum: s.require_quorum,
        },
    };
    Ok(PluginManifestSpec {
        version: wire.version,
        sections: wire.sections,
        plugin_id: wire.plugin_id.as_str().into(),
        verifying_key: key.map_err(|_| Error::ManifestRefused)?,
        purpose: PurposeId::new(wire.purpose),
        grants: wire
            .grants
            .into_iter()
            .map(grant)
            .collect::<Result<_, _>>()?,
        effects: wire.effects,
        webhooks: wire.webhooks.into_iter().map(webhook).collect(),
        admission,
    })
}

fn bounded<const N: usize>(text: &str) -> Result<BoundedString<N>, Error> {
    BoundedString::new(text).map_err(|_| Error::ManifestRefused)
}
