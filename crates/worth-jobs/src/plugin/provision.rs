//! Where a plugin's standing is provisioned: the names it holds in both
//! homes, the grants its manifest installs, its workload's registration
//! and the two governance commits that claim and activate it.
use std::time::Duration;

use worth_query_host::{Ability, Derivation, Domain, EntityId, Grant, GrantTarget, Home, Rights};
use worth_sso::{IdentityHome, WorkloadKind, WorkloadSpec};

use super::manifest::{GrantSpec, PluginId, PluginManifest};
use super::record::{read, PluginProgram, PluginRecord, PluginState};
use crate::intake_records::hex;
use crate::Error;

/// The rights that disclose a row.
const DISCLOSES: Rights = Rights::NONE
    .with(Ability::Read)
    .with(Ability::ReadSensitive)
    .with(Ability::Reveal);

/// The rights that disclose a restricted field.
const SENSITIVE: Rights = Rights::NONE
    .with(Ability::ReadSensitive)
    .with(Ability::Reveal);

/// How long each of a plugin's workload tokens lives.
const TOKEN_TTL: Duration = Duration::from_secs(300);

/// Where a plugin's identity lives in both homes: its workload's name in
/// the identity home, `plugin.<digest>`, 224 bits of a domain-separated
/// digest of the home's whole id and the plugin's, and the directory key
/// that names its principal in every home, `worth:workload:<workload>`.
pub(super) struct Names {
    pub workload: String,
    pub key: Vec<u8>,
    audience: String,
}

pub(super) fn names<P>(home: &Home<P>, id: &PluginId) -> Names {
    let home_id = home.home_id().to_bytes();
    let digest = Derivation::new(Domain::Effect)
        .fixed(b"worth.jobs.plugin_workload\0")
        .fixed(&home_id)
        .fixed(id.as_str().as_bytes())
        .finish();
    let workload = format!("plugin.{}", hex(digest.get(..28).unwrap_or_default()));
    Names {
        key: format!("worth:workload:{workload}").into_bytes(),
        audience: audience(home),
        workload,
    }
}

/// The audience every plugin workload token of `home` names.
pub(super) fn audience<P>(home: &Home<P>) -> String {
    format!("worth.home.{}", hex(&home.home_id().to_bytes()))
}

/// How entry `spec` splits into the rights bound to the plugin's purpose
/// and those it holds for every purpose. A branch's rights open no row and
/// stay unbound. On a data target every right that only discloses is
/// bound; a write is authorized for no purpose and reads the rows it
/// writes, so `Read` beside `Write` stays unbound with it.
fn split(spec: &GrantSpec) -> (Rights, Rights) {
    if matches!(spec.target, GrantTarget::Branch(_)) {
        return (Rights::NONE, spec.rights);
    }
    let reads = match spec.rights.contains(Ability::Write) {
        true => SENSITIVE,
        false => DISCLOSES,
    };
    let bound = spec.rights.intersect(reads);
    (bound, spec.rights.without(bound))
}

/// The grants plugin `manifest` holds once active: for each entry, its
/// unbound rights and its rights bound to the plugin's purpose, each under
/// an id of its own, so a suspension revokes exactly these.
pub(super) fn grants_of<P>(
    home: &Home<P>,
    manifest: &PluginManifest,
    principal: EntityId,
) -> Vec<Grant> {
    let g = home.governance();
    let id = manifest.plugin_id().as_str();
    let mut grants = Vec::new();
    for (i, spec) in manifest.grants().iter().enumerate() {
        let (bound, free) = split(spec);
        let label = format!("worth.jobs.plugin\0{id}\0{i}");
        if !free.is_empty() {
            grants.push(Grant::allow(
                g.grant_id(label.as_bytes()),
                principal,
                free,
                spec.target,
            ));
        }
        if !bound.is_empty() {
            let label = format!("{label}\0purpose");
            let allow = Grant::allow(g.grant_id(label.as_bytes()), principal, bound, spec.target);
            grants.push(allow.for_purpose(manifest.purpose()));
        }
    }
    grants
}

/// Registers `manifest`'s workload in `idp`, or finds it registered
/// exactly so by a call cut off before the home activated it. A workload
/// registered otherwise under its name is refused as a conflict, and a
/// revoked one as inactive: it is never adopted.
pub(super) fn register(
    idp: &IdentityHome,
    manifest: &PluginManifest,
    names: &Names,
) -> Result<(), Error> {
    let spec = WorkloadSpec::new(
        &names.workload,
        WorkloadKind::Plugin,
        manifest.verifying_key().clone(),
        manifest.purpose(),
        &names.audience,
        TOKEN_TTL,
    )?;
    match idp.enroll_workload(spec) {
        Ok(_) => Ok(()),
        Err(worth_sso::Error::WorkloadRefused) => Err(Error::PluginConflict),
        Err(worth_sso::Error::WorkloadRevoked) => Err(Error::PluginInactive),
        Err(error) => Err(error.into()),
    }
}

/// Revokes the plugin's workload; one never registered has no token.
pub(super) fn retire(idp: &IdentityHome, names: &Names) -> Result<(), Error> {
    match idp.revoke_workload(&names.workload) {
        Ok(()) | Err(worth_sso::Error::ClientRefused) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Claims `manifest`'s id with an installing record, unless a record of
/// it stands; answers the state its record is in.
pub(super) fn claim<P: PluginProgram>(
    home: &Home<P>,
    manifest: &PluginManifest,
    names: &Names,
) -> Result<PluginState, Error> {
    home.govern(|g| {
        let principal = g.principal_id(&names.key);
        match read(g, manifest.plugin_id())? {
            None => {
                g.put_record(PluginRecord::installing(manifest, principal)?)?;
                Ok(PluginState::Installing)
            }
            Some(record) if !record.records(manifest.digest()) => Err(Error::PluginConflict),
            Some(record) => Ok(record.state()),
        }
    })
}

/// Activates the principal of a plugin still installing `manifest`, with
/// its grants, and marks it active, in one governance commit.
pub(super) fn activate<P: PluginProgram>(
    home: &Home<P>,
    manifest: &PluginManifest,
    names: &Names,
) -> Result<(), Error> {
    home.govern(|g| {
        let mut record = read(g, manifest.plugin_id())?.ok_or(Error::UnknownPlugin)?;
        match record.state() {
            _ if !record.records(manifest.digest()) => return Err(Error::PluginConflict),
            PluginState::Suspended => return Err(Error::PluginInactive),
            PluginState::Active => return Ok(()),
            PluginState::Installing => {}
        }
        let principal = g.set_principal(&names.key, true)?;
        for grant in grants_of(home, manifest, principal) {
            g.grant(&grant)?;
        }
        record.set(PluginState::Active);
        Ok(g.put_record(record)?)
    })
}
