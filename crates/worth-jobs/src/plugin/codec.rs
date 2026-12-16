//! A manifest's canonical encoding: rights as builtin and custom bit sets,
//! targets as the job records encode them, text bounded, and the signed
//! envelope a publisher hands out.
use worth_query_decl::{AbilityId, BoundedString, WorthBinaryValue};
use worth_query_host::{Ability, PurposeId, Rights};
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
    custom: u64,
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

/// `rights` as builtin and custom bit sets.
fn bits(rights: Rights) -> (u16, u64) {
    let builtin = Ability::ALL.iter().enumerate();
    let builtin = builtin.filter(|&(_, &a)| rights.contains(a));
    let custom = (0..AbilityId::CAPACITY).filter_map(AbilityId::new);
    let custom = custom.filter(|&id| rights.contains(Ability::Custom(id)));
    (
        builtin.fold(0, |b, (i, _)| b | (1 << i)),
        custom.fold(0, |b, id| b | (1 << id.get())),
    )
}

fn rights((builtin, custom): (u16, u64)) -> Rights {
    let set = |bit: usize| builtin & (1 << bit) != 0;
    let held = Ability::ALL.iter().enumerate().filter(|(i, _)| set(*i));
    let held = held.fold(Rights::NONE, |r, (_, &a)| r.with(a));
    let slots = (0..AbilityId::CAPACITY).filter_map(AbilityId::new);
    let slots = slots.filter(|id| custom & (1 << id.get()) != 0);
    slots.fold(held, |r, id| r.with(Ability::Custom(id)))
}

pub(super) fn wire(spec: &PluginManifestSpec) -> Result<Wire, Error> {
    let grant = |g: &GrantSpec| -> Result<WireGrant, Error> {
        let (builtin, custom) = bits(g.rights);
        let target = InlineBytes::try_new(encode_target(g.target))?;
        Ok(WireGrant {
            builtin,
            custom,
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
            rights: rights((g.builtin, g.custom)),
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
